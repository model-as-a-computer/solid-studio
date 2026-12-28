// Route and membership data come from the same read-only engine replies as the CSV.
const openMember = (() => {
  const filter = byId("partFilter"), list = byId("componentList"), compact = byId("component");
  const all = "全部零件", solid = "零件实体", open = "需修复", buy = "外购中";
  const flat = "缺厚度";
  let group, shown, active;
  const basis = m=>m.study.budget_basis==="unavailable" ? flat : m.edges ? open : m.study.assigned==="standard_hardware" ? buy : solid;
  function reveal() {
    const button = list.querySelector('[aria-pressed="true"]');
    if (!button || !list.getClientRects().length) return;
    const box = list.getBoundingClientRect(), bounds = button.getBoundingClientRect();
    if (bounds.bottom > box.bottom || bounds.top < box.top)
      list.scrollTop += bounds.top - box.top - (box.height-bounds.height)/2;
  }
  function confirmed(member) {
    const proof=member.reopened;
    byId("confirmed").hidden=!proof;
    byId("afterQuotes").replaceChildren();
    if (!proof) return;
    const use=proof.usage, kind=use.method, label=routes[kind][0];
    const earlier=quote(member,kind).unit_cost_cny;
    const actual=proof.quotes.find(q=>q.qty===200).unit;
    byId("confirmedName").textContent=label+" 确认切片后，200 件单价从 "+money(earlier)+" 调整为 "+money(actual);
    byId("usage").textContent=kind==="fdm" ?
      proof.layers+" 层 · 耗材 "+use.filament_g+" g（"+money(use.material_cny)+"） · 机时 "+use.minutes+" 分钟" :
      proof.layers+" 层 · 树脂用量（含支撑）"+use.resin_cm3+" cm³ · 表面积 "+(+proof.area_cm2.toFixed(3))+" cm²";
    for (const q of proof.quotes) {
      const title=q.qty.toLocaleString("zh-CN")+" 件 · "+money(q.unit)+" / 件";
      const btn=addButton("afterQuotes",q.qty,()=>{
        showZoom(portable ? portable.images[q.src] : q.src,member.study.part_id+" · "+label+" 核价 · "+title);
      });
      btn.textContent=title;
    }
  }
  function select(member,save=true) {
    const study = member.study;
    active = study.part_id;
    compact.value = active;
    choose("componentList",active);
    for (const btn of list.children) btn.tabIndex = btn.value === active ? 0 : -1;
    reveal();
    const block = basis(member)===open, purchase = basis(member)===buy, missing = basis(member)===flat;
    const assigned = purchase ? "外购" : routes[study.assigned][0];
    byId("componentName").textContent = active;
    byId("seeAssembly").href = "#tour/"+group.scene;
    byId("seeQuote").onclick=()=>{
      const src=member.desktop.src;
      showZoom(portable ? portable.images[src] : src,group.title+" · "+study.part_id+" · 工艺报价 · 200 件");
    };
    byId("componentSize").textContent = group.file+"  ·  "+mm(member.size_mm)+"  ·  初始分配 "+assigned+"  ·  待确认";
    byId("componentNote").classList.toggle("warn",block||purchase||missing);
    byId("componentNote").textContent = missing ?
      "这是没有厚度的显示面，无法计算实体或方坯体积。五种工艺都保留复核建议，补全厚度并修复网格后再估价。" : block ?
      "网格有 "+member.edges.toLocaleString("zh-CN")+" 条问题边，五种工艺均需先修复。以下仅按同尺寸实心方坯试算，零件和整机价格待估。" :
      purchase ? "这个零件按外购处理。以下是五种自制工艺的对比，仍保留原采购选择。更改前需复核采购规格和制造条件。" :
      "实体检查通过。打印需核对成形尺寸，注塑需核对开模方向，CNC 需核对刀具可达性。试算不会确认工艺。";
    const unit = block ? "方坯单价" : "每件估算", lot = block ? "200 件方坯" : "200 件估算";
    byId("amountLabel").textContent = unit;
    byId("lotLabel").textContent = lot;
    function price(amount,label) {
      const cell = tag("td",amount==null ? "待估" : money(amount),"price");
      cell.dataset.column = label;
      return cell;
    }
    byId("memberPrices").replaceChildren(...routeKeys.map(key=>{
      const trial = quote(member,key), row = tag("tr"), head = tag("th",routes[key][0]);
      head.scope = "row";
      const delta = trial.difference_per_piece_cny;
      const change = tag("td",delta==null ? "—" : delta===0 ? "持平" :
        (delta>0 ? "+" : "−")+money(Math.abs(delta)),"price");
      change.dataset.column="较当前 / 件";
      if (trial.assigned) row.setAttribute("aria-current","true");
      row.append(head,price(trial.unit_cost_cny,unit),price(trial.batch_cost_cny,lot),change,tag("td",trial.next_check,"how"));
      return row;
    }));
    byId("memberTool").textContent = missing ? "当前无可用报价" : "注塑整批估算已含模费 "+money(quote(member,"mold").tooling_included_cny);
    confirmed(member);
    receipt("memberRecord",member);
    if (save) storeLink("part/"+group.scene+"/"+active);
  }
  function refresh(id,save=true) {
    shown = group.members.filter(m=>filter.value===all||filter.value===basis(m));
    list.replaceChildren();
    compact.replaceChildren();
    for (const m of shown) {
      const name = m.study.part_id, type = basis(m);
      addButton("componentList",name,()=>select(m)).append(tag("span",name),tag("small",type,type===solid?"eligible":"warn"));
      compact.add(new Option(name+" · "+type,name));
    }
    select(shown.find(m=>m.study.part_id===id) || shown[0],save);
  }
  function load(scene,id,save=true) {
    const next = assemblies.find(a=>a.scene===scene);
    if (!next || (id && !next.members.some(m=>m.study.part_id===id))) return false;
    group = next;
    choose("assemblies",group.scene);
    filter.replaceChildren();
    for (const key of [all,solid,open,flat,buy]) {
      const n = group.members.filter(m=>key===all||key===basis(m)).length;
      if (n) filter.add(new Option(key+" · "+n,key));
    }
    refresh(id,save);
    return true;
  }
  for (const a of assemblies) {
    const btn = addButton("assemblies",a.scene,key=>load(key));
    btn.append(tag("span",a.title),tag("small",a.members.length+" 件"));
  }
  filter.onchange = ()=>refresh(active);
  compact.onchange = ()=>select(shown[compact.selectedIndex]);
  window.addEventListener("resize",reveal);
  const first = assemblies[0];
  load(first.scene, first.members.find(m=>basis(m)===solid)?.study.part_id,false);
  return load;
})();
