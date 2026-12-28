// The small walkthrough examples use the same ordered triangle coordinates as
// the recorded price requests. Render without WebGL, network access or imports.
const selectGeometry = (()=>{
  const canvas = byId("shape"), ctx = canvas.getContext("2d");
  const isolate = byId("isolate"), reset = byId("reset");
  const memory = new Map();
  let current = -1, selected = 0, solo = false, models = [];
  let yaw, pitch, pointer = null, pending = false, target;

  function decode(sha) {
    if (memory.has(sha)) {
      const xyz = memory.get(sha);
      return {xyz,view:new Float64Array(xyz.length)};
    }
    const bytes = Uint8Array.from(atob(meshes[sha]),ch=>ch.charCodeAt(0));
    const source = new DataView(bytes.buffer);
    const xyz = new Float64Array(bytes.length/4);
    for (let i=0; i<xyz.length; ++i) xyz[i] = source.getFloat32(i*4,true);
    const result = {xyz, view:new Float64Array(xyz.length)};
    memory.set(sha,xyz);
    return result;
  }
  function buffer() {
    const ratio = Math.min(Math.max(1.5,devicePixelRatio || 1),2);
    const width = Math.max(1,Math.round(canvas.clientWidth * ratio));
    const height = Math.max(1,Math.round(canvas.clientHeight * ratio));
    if (!target || canvas.width !== width || canvas.height !== height) {
      canvas.width = width;
      canvas.height = height;
      target = { width,height,ratio, image:ctx.createImageData(width,height),
                 z:new Float32Array(width*height), owner:new Int16Array(width*height) };
    }
    target.z.fill(-Infinity);
    target.owner.fill(-1);
    target.image.data.fill(0);
    return target;
  }
  function triangle(v,i,member,scene) {
    const {width,height,image,z,owner} = scene;
    const ax=v[i], ay=v[i+1], az=v[i+2];
    const bx=v[i+3], by=v[i+4], bz=v[i+5];
    const cx=v[i+6], cy=v[i+7], cz=v[i+8];
    const ux=bx-ax, uy=by-ay, uz=bz-az, vx=cx-ax, vy=cy-ay, vz=cz-az;
    const nx=uy*vz-uz*vy, ny=uz*vx-ux*vz, nz=ux*vy-uy*vx;
    if (Math.abs(nz)<1e-7) return;
    const norm = Math.hypot(nx,ny,nz);
    const diffuse = (-.33*nx-.64*ny+.69*nz) * Math.sign(nz) / norm;
    const light = .53 + .41*Math.max(-.32,diffuse) + .06*(1-Math.abs(nz)/norm);
    const color = member === selected ? [118,239,199] : [155,187,213];
    const r=Math.round(light*color[0]), g=Math.round(light*color[1]), b=Math.round(light*color[2]);
    const x1=Math.max(0,Math.ceil(Math.min(ax,bx,cx)));
    const x2=Math.min(width-1,Math.floor(Math.max(ax,bx,cx)));
    const y1=Math.max(0,Math.ceil(Math.min(ay,by,cy)));
    const y2=Math.min(height-1,Math.floor(Math.max(ay,by,cy)));
    const pixels = image.data;
    for(let y=y1;y<=y2;y++) {
      for(let x=x1;x<=x2;x++) {
        const u=((x-ax)*vy-(y-ay)*vx)/nz;
        const v2=(ux*(y-ay)-uy*(x-ax))/nz;
        if (u < -1e-8 || v2 < -1e-8 || u+v2>1.00000001) continue;
        const depth=az+u*uz+v2*vz, index=y*width+x;
        if (depth < z[index] - 1e-5 || (Math.abs(depth-z[index])<=1e-5 && owner[index]===selected)) continue;
        z[index]=depth;
        owner[index]=member;
        const offset=index*4;
        pixels[offset]=r; pixels[offset+1]=g; pixels[offset+2]=b; pixels[offset+3]=255;
      }
    }
  }
  function draw() {
    pending=false;
    if (current < 0) return;
    const scene=buffer();
    const {width,height,ratio,image,owner}=scene;
    const c=Math.cos(yaw),s=Math.sin(yaw),p=Math.sin(pitch),q=Math.cos(pitch);
    let xmin=Infinity, xmax=-Infinity, ymin=Infinity, ymax=-Infinity;
    const indices=models.map((_,idx)=>idx).filter(idx=>!solo || idx===selected);
    for(const id of indices) {
      const {xyz,view}=models[id];
      for(let i=0;i<xyz.length;i+=3) {
        const x=xyz[i], y=xyz[i+1], z=xyz[i+2], a=s*x+c*y;
        const u=c*x-s*y, v=-a*p-z*q;
        view[i]=u; view[i+1]=v; view[i+2]=z*p-a*q;
        xmin=Math.min(xmin,u); xmax=Math.max(xmax,u);
        ymin=Math.min(ymin,v); ymax=Math.max(ymax,v);
      }
    }
    const scale=.91*Math.min((width-26*ratio)/Math.max(.1,xmax-xmin),
                              (height-84*ratio)/Math.max(.1,ymax-ymin));
    const dx=width/2-(xmin+xmax)*scale/2;
    const dy=height/2+5*ratio-(ymin+ymax)*scale/2;
    for(const id of indices) {
      const v=models[id].view;
      for(let i=0;i<v.length;i+=3) {
        v[i]=v[i]*scale+dx;
        v[i+1]=v[i+1]*scale+dy;
        v[i+2]*=scale;
      }
      for(let i=0;i<v.length;i+=9) triangle(v,i,id,scene);
    }
    // Separate touching bodies and mark visible silhouettes.
    const pixels=image.data;
    for(let i=width;i<owner.length-width;i++) {
      const j=owner[i];
      if (j<0 || (j===owner[i-1] && j===owner[i+1] && j===owner[i-width] && j===owner[i+width])) continue;
      const offset=i*4;
      pixels[offset]=j===selected ? 169:72;
      pixels[offset+1]=j===selected ? 255:99;
      pixels[offset+2]=j===selected ? 226:122;
    }
    ctx.putImageData(image,0,0);
    canvas.dataset.frame = [current,selected,solo?1:0,yaw,pitch].join("/");
  }
  function redraw() {
    if (!pending) { pending=true; requestAnimationFrame(draw); }
  }
  function turn(dx,dy) {
    yaw += dx;
    pitch = Math.min(Math.PI/2, Math.max(-Math.PI/2,pitch+dy));
    redraw();
  }
  function initialPose() {
    yaw = .55;
    pitch = .71;
    redraw();
  }
  function focusOne(flag) {
    solo=flag;
    isolate.setAttribute("aria-pressed",String(flag));
    isolate.textContent = flag ? "显示全部" : "只看本件";
    redraw();
  }
  function pick(event) {
    if (!target || solo) return;
    const rect = canvas.getBoundingClientRect();
    const x=Math.floor((event.clientX-rect.left)*canvas.width/rect.width);
    const y=Math.floor((event.clientY-rect.top)*canvas.height/rect.height);
    if (x<0 || x>=canvas.width || y<0 || y>=canvas.height) return;
    const id=target.owner[x+y*canvas.width];
    if (id>=0 && id!==selected) showMember(current,id);
  }
  canvas.addEventListener("pointerdown",e=>{
    if (!e.isPrimary || e.button!==0) return;
    canvas.setPointerCapture(e.pointerId);
    pointer = {id:e.pointerId,x:e.clientX,y:e.clientY,dragged:false};
  });
  canvas.addEventListener("pointermove",e=>{
    if (!pointer || e.pointerId!==pointer.id) return;
    const dx=e.clientX-pointer.x, dy=e.clientY-pointer.y;
    if (!pointer.dragged && Math.hypot(dx,dy)<4) return;
    pointer.dragged=true;
    pointer.x=e.clientX;
    pointer.y=e.clientY;
    turn(dx*.012,-dy*.012);
  });
  canvas.addEventListener("pointerup",e=>{
    if (pointer && pointer.id===e.pointerId && !pointer.dragged) pick(e);
    pointer=null;
  });
  canvas.addEventListener("lostpointercapture",()=>{pointer=null});
  canvas.addEventListener("keydown",e=>{
    const steps = {ArrowLeft:[-.16,0], ArrowRight:[.16,0], ArrowUp:[0,.16], ArrowDown:[0,-.16]};
    if (Object.hasOwn(steps,e.key)) turn(...steps[e.key]);
    else if (e.key==="Home") initialPose();
    else return;
    e.preventDefault();
  });
  reset.onclick=()=>{focusOne(false); initialPose()};
  isolate.onclick=()=>focusOne(!solo);
  new ResizeObserver(redraw).observe(canvas);
  return function (index,num) {
    const samples=members(index), item=samples[num];
    if (index !== current) {
      current=index;
      models=samples.map(s=>decode(s.mesh_sha256));
      isolate.disabled = models.length===1;
      focusOne(false);
      initialPose();
    }
    selected=num;
    byId("picked").textContent="● " + item.study.part_id + " · " + (models[num].xyz.length/9) + " 个三角面";
    byId("center").textContent="包围盒中心 (" + item.center_mm.map(x=>+x.toFixed(3)).join(", ") + ") mm";
    redraw();
  };
})();
