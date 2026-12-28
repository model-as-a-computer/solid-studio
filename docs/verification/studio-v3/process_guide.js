// Chapter selection and search operate on the same checked frames as the full tour.
const showScene = (() => {
  const topic = byId("topic"), query = byId("find"), list = byId("scenes"), menu = byId("scene");
  const rows = walk.map((r,i)=>({...r, number:String(i+1).padStart(2,"0"),
    text:[r.title,r.topic,r.key,r.action,r.result].join(" ").toLowerCase()}));
  const topics = Array.from(new Set(rows.map(r=>r.topic)));
  topic.add(new Option("全部环节",""));
  for (const name of topics) topic.add(new Option(name,name));
  let filtered = [], current = -1;
  function select(index,save=true,focus=false) {
    if (!filtered.length) return;
    current = (index+filtered.length)%filtered.length;
    const row = filtered[current];
    byId("matches").textContent = (current+1)+" / "+filtered.length;
    byId("chapter").textContent = row.number + "  /  " + row.topic;
    byId("subject").textContent = row.title;
    byId("action").textContent = row.action;
    byId("observation").textContent = row.result;
    byId("sceneLabel").textContent = "桌面实录 · 第 "+row.position+" 帧，共 "+row.count+" 帧";
    const [width,height] = row.size;
    byId("shot").width = width;
    byId("shot").height = height;
    const run = "walkthrough.html#run-"+row.key+"/"+row.position;
    frame("shot","runScene","rawScene",{run,src:row.src},row.title+" · Studio 桌面实录");
    if (!portable) byId("layoutScene").href = "layout.html#"+row.src;
    menu.value = row.key;
    choose("scenes",row.key);
    const btn = list.children[current];
    for (const button of list.children) button.tabIndex = button === btn ? 0 : -1;
    const box = list.getBoundingClientRect(), bounds = btn.getBoundingClientRect();
    if (bounds.bottom > box.bottom || bounds.top < box.top)
      list.scrollTop += bounds.top - box.top - (box.height-bounds.height)/2;
    if (focus) btn.focus({preventScroll:true});
    if (save) storeLink("tour/"+row.key);
  }
  function filter(key,save=true) {
    const words = query.value.toLowerCase().trim().split(/\s+/);
    filtered = rows.filter(r=>(!topic.value || r.topic===topic.value) && words.every(w=>r.text.includes(w)));
    const empty = !filtered.length;
    byId("tourResults").hidden = empty;
    byId("noMatch").hidden = !empty;
    for (const id of ["previous","next"]) byId(id).disabled = filtered.length<=1;
    list.replaceChildren();
    menu.replaceChildren();
    if (empty) {
      current = -1;
      byId("matches").textContent = "无匹配";
      if (save) storeLink("tour");
      return;
    }
    for (const [i,row] of filtered.entries()) {
      addButton("scenes",row.key,()=>select(i)).append(tag("small",row.number),tag("span",row.title));
      menu.add(new Option(row.number+"　"+row.title,row.key));
    }
    select(Math.max(0,filtered.findIndex(r=>r.key===key)),save);
  }
  function reset(key,save=true) {
    topic.value = query.value = "";
    filter(key,save);
  }
  byId("clearSearch").onclick = ()=>reset(filtered[current]?.key);
  byId("previous").onclick = ()=>select(current-1);
  byId("next").onclick = ()=>select(current+1);
  menu.onchange = ()=>select(menu.selectedIndex);
  topic.onchange = ()=>filter();
  query.oninput = e=>{ if(!e.isComposing) filter(filtered[current]?.key); };
  query.oncompositionend = ()=>filter(filtered[current]?.key);
  list.addEventListener("keydown", e=>{
    const index = {ArrowUp:current-1,ArrowDown:current+1,Home:0,End:filtered.length-1};
    if (!Object.hasOwn(index,e.key)) return;
    e.preventDefault();
    select(index[e.key],true,true);
  });
  for (const evt of ["resize","pageshow"]) window.addEventListener(evt,()=>{
    if (current>=0 && list.getClientRects().length) select(current,false);
  });
  reset(null,false);
  return reset;
})();
