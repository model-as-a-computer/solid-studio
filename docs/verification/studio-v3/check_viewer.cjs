// Exercise the report on disk using an installed Playwright browser.
const playwright=require(process.env.PLAYWRIGHT_MODULE || 'playwright')
const {join}=require('node:path')
const {pathToFileURL,fileURLToPath}=require('node:url')
const {existsSync,readFileSync}=require('node:fs')
const assert=require('node:assert/strict')
async function checkEngineering(page,url){
 const audit=new URL("engineering.html",url).href
 const materials=JSON.parse(readFileSync(new URL("materials.json",audit),"utf8"))
 const mesh=JSON.parse(readFileSync(new URL("mesh-audit.json",audit),"utf8"))
 const robot=JSON.parse(readFileSync(new URL("receipts/"+mesh.revision+".json",audit),"utf8"))
 await page.setViewportSize({width:1370,height:900})
 await page.goto(audit+"#materials/pc_abs")
 const evidence=await page.locator("#data").evaluate(el=>JSON.parse(el.textContent))
 assert.deepEqual(evidence.materials,materials)
 assert.deepEqual(evidence.mesh,mesh)
 const grades=Object.keys(evidence.grades)
 assert.equal(grades.length,50)
 assert.equal(Object.keys(mesh.parts).length,28)
 assert.equal(await page.locator("#list a").count(),50)
 await page.fill("#q","PC-345K")
 assert.equal(await page.locator("#list a").count(),1)
 assert.equal(await page.inputValue("#mobile"),"pc_abs")
 await page.fill("#q","missing-id")
 assert(await page.isVisible("#empty"))
 assert(!await page.isVisible("#view"))
 await page.click("#reset")
 await page.selectOption("#filter","open")
 assert.equal(await page.locator("#list a").count(),12)
 assert.equal(await page.locator("#measurements table").count(),0)
 await page.click("#rob")
 await page.selectOption("#filter","good")
 assert.equal(await page.locator("#list a").count(),4)
 await page.keyboard.press("Tab")
 await page.click("#next")
 assert.equal(await page.inputValue("#mobile"),"left_finger_b")
 await page.keyboard.press("ArrowLeft")
 await page.waitForURL(/#mesh\/left_finger_a$/)
 await page.reload()
 assert.equal(await page.inputValue("#mobile"),"left_finger_a")
 for(const [group,ids] of [["mesh",Object.keys(mesh.parts)],["materials",grades]]){
   const result=await page.evaluate(({group,ids})=>{
     const links=new Set()
     const rows=ids.map(id=>{
       route("#"+group+"/"+id)
       const read=q=>document.querySelector(q)
       for(const a of document.querySelectorAll("a[href]"))links.add(a.href)
       const tables=Array.from(document.querySelectorAll("table"),t=>
         Array.from(t.tBodies[0].rows,r=>Array.from(r.cells,c=>c.textContent)))
       return {id:read("#mobile").value,detail:JSON.parse(read("#json").textContent),
               open:read("#status").dataset.open==="true",tables}
     })
     return {rows,links:[...links]}
   },{group,ids})
   for(const a of result.links)assert.ok(a.startsWith("file:")&&existsSync(fileURLToPath(a)),a)
   assert.deepEqual(result.rows.map(r=>r.id),ids)
   for(const {id,detail,open,tables} of result.rows){
     if(group==="mesh"){
       assert.deepEqual(detail,mesh.parts[id])
       assert.equal(open,robot.release_gates[4].invalid_solids.includes(id))
       assert.equal(detail.output_sha256,robot.geometry[id].slice_mesh_sha256)
       const totals=tables[0][3].slice(1).map(n=>Number(n.replaceAll(",","")))
       assert.deepEqual(totals.slice(2),[detail.engine_grid_errors,detail.packed_grid_errors])
       assert.equal(tables[1][1][1].replaceAll(",",""),String(detail.source_detail.triangles_with_repeated_vertex))
     }else if(materials.insufficient_injection_data.includes(id)){
       assert(open&&detail.insufficient_injection_data&&detail.id===id)
       assert.equal(tables.length,0)
     }else{
       assert(!open)
       assert.deepEqual(detail,materials.measured[id])
       assert.equal(tables.length,id==="pc_abs"?3:2)
       const pair=[detail.straight,detail.conformal]
       assert.deepEqual(tables[0][3].slice(1),pair.map(r=>r.cycle_s.toFixed(2)))
       assert.deepEqual(tables[0][5].slice(1),pair.map(r=>r.warpage_mm.toFixed(5)))
       assert.deepEqual(tables[1][5].slice(1),pair.map(r=>r.calculix.max_vector_error_mm.toExponential(3)))
       if(id==="pc_abs")assert.deepEqual(tables[2].map(r=>r.slice(1)),
         Object.values(materials.water_boundary.cases).map(r=>[r.straight.cooling_s.toFixed(2),r.conformal.cooling_s.toFixed(2)]))
     }
   }
   for(const width of [320,390,760,790,1080,1440]){
     await page.setViewportSize({width,height:850})
     const overflow=await page.evaluate(({group,ids})=>{
       const issues=[]
       for(const id of ids){
         route("#"+group+"/"+id)
         document.querySelector("#raw").open=true
         const bad=[document.documentElement,...document.querySelectorAll("th,td,table,pre")].find(
           el=>el.scrollWidth>el.clientWidth+1)
         if(bad)issues.push([id,bad.tagName,bad.textContent.slice(0,32)])
       }
       return issues
     },{group,ids})
     assert.deepEqual(overflow,[],group+" at "+width)
   }
 }
 console.log("Checked 28 triangle meshes, all 50 grades, 76 comparisons and five PC/ABS water settings")
}

async function checkGates(page,tour,report){
 const rows=report.gate_records
 const source=rows.map(r=>JSON.parse(readFileSync(new URL(r.receipt,tour),"utf8")))
 const route=(r,n)=>"#release/"+r.screen.slice("#run-".length)+"/G"+n
 const links=new Set()
 await page.goto(tour+"#release")
 await page.waitForSelector("#rows tr")
 const records=await page.evaluate(()=>{
   const result=[]
   const el=id=>document.getElementById(id)
   for(const row of el("rows").rows){
     for(const b of row.querySelectorAll("button")){
       b.click()
       if(!el("receipt").open)throw Error("Missing gate inspector")
       const chosen=el("gateButtons").querySelectorAll("[aria-pressed=true]")
       if(chosen.length!==1)throw Error("Wrong active gate")
       result.push({title:el("gateTitle").textContent, id:el("receiptID").textContent,
         current:chosen[0].textContent, note:el("gateNotes").innerText,
         shot:el("gateShot").getAttribute("href"),file:el("gateFile").getAttribute("href"),
         other:el("gateCompare").getAttribute("href"),gate:JSON.parse(el("gateEvidence").textContent)})
       el("dismiss").click()
     }
   }
   return result
 })
 assert.equal(records.length,8*rows.length)
 for(const [i,item] of records.entries()){
   const ri=Math.floor(i/8),gi=i%8,r=rows[ri],g=source[ri].release_gates[gi]
   const other=rows.find(row=>row.assembly===r.assembly&&row!==r)
   assert.deepEqual(item.gate,g)
   assert.equal(item.shot,"walkthrough.html"+r.screen)
   assert.equal(item.file,r.receipt)
   assert.equal(item.other,other?route(other,gi+1):null)
   assert(item.id.includes(source[ri].revision.slice(0,10)))
   assert(item.title.startsWith(g.id+" · ")&&item.title.endsWith(g.passed?"Passed":"Open"))
   assert.equal(item.current,g.id+" "+(g.passed?"✓":"—"))
   assert(item.note.trim())
   assert.doesNotMatch(item.note,/NaN|undefined|\[object Object\]/)
   if(g.id==="G4"){
     if(g.not_applicable)assert.match(item.note,/No assembly fit trial applies/)
     else{
       if(g.trials>0)assert(item.note.includes(g.passing_trials+" / "+g.trials))
       if(g.estimated_tip_drift_mm!==null)assert(item.note.includes(g.estimated_tip_drift_mm.toFixed(2)+" mm"))
     }
   }
   links.add(route(r,gi+1))
 }
 assert.equal(links.size,records.length)
 const revised=rows.find(r=>r.assembly==="bearing"&&r.passed===6)
 const before=rows.find(r=>r.assembly==="bearing"&&r.passed===5)
 await page.goto(tour+route(revised,4))
 await page.waitForSelector("#receipt[open]")
 assert.match(await page.innerText("#gateNotes"),/994 \/ 1000.*\n.*1\.39 mm.*0\.50 mm/)
 await page.click("#gateCompare")
 await page.waitForURL(url=>url.hash===route(before,4))
 assert.match(await page.textContent("#gateNotes"),/956 \/ 1000/)
 await page.locator("#gateButtons button").nth(4).click()
 await page.waitForURL(url=>url.hash===route(before,5))
 await page.reload()
 assert.match(await page.textContent("#gateNotes"),/bearing_part_03/)
 await page.keyboard.press("Escape")
 await page.waitForURL(url=>url.hash==="#release")
 assert.equal(await page.locator("#receipt").isVisible(),false)
 for(const width of [320,390,768,1440]){
   await page.setViewportSize({width,height:800})
   const problems=await page.evaluate(()=>{
     const issues=[]
     const panel=document.getElementById("receipt")
     for(const row of document.querySelectorAll("#rows tr")){
       row.querySelector("button").click()
       for(const b of document.querySelectorAll("#gateButtons button")){
         b.click()
         document.getElementById("rawGate").open=true
         const {x,right}=panel.getBoundingClientRect()
         if(x<0||right>innerWidth+1||panel.scrollWidth>panel.clientWidth+1)
           issues.push([row.cells[0].textContent,b.textContent])
       }
       document.getElementById("dismiss").click()
     }
     return issues
   })
   assert.deepEqual(problems,[],width+"px release inspection")
 }
 await page.waitForURL(url=>url.hash==="#release")
 console.log("Verified "+records.length+" gate controls against "+rows.length+" manifests and compared both bracket revisions")
}

async function checkTour(page,url,routes,report){
 const tour=new URL("index.html",url).href
 await page.setViewportSize({width:1440,height:900})
 await page.goto(tour)
 const guide=await page.locator("#data").evaluate(el=>JSON.parse(el.textContent))
 assert.equal(guide.stops.length,report.stats.scenarios)
 assert.deepEqual(guide.stats,report.stats)
 assert.equal(await page.locator("#list a").count(),guide.stops.length)
 assert.equal(await page.locator("#groupList a").count(),5)
 assert.equal(await page.locator("#findings details").count(),22)
 let screens=0
 for(const [i,stop] of guide.stops.entries()){
   if(i)await page.keyboard.press('ArrowRight')
   await page.waitForFunction(key=>document.querySelector("#list [aria-current=step]").hash==="#"+key,stop.key)
   assert.equal(await page.textContent("#title"),stop.title)
   assert.equal(await page.textContent("#caption"),stop.caption)
   assert.equal(await page.locator("#compact").inputValue(),stop.key)
   assert.equal(await page.locator("#frame").inputValue(),String(stop.frame))
   assert.equal(await page.locator("#frame option").count(),stop.frames.length)
   const image=stop.frames[stop.frame-1]
   assert.equal(await page.locator("#shot").evaluate(async img=>{await img.decode();return img.getAttribute("src")}),"frames/"+image)
   for(const id of ["#full","#original"])assert.equal(await page.getAttribute(id,"href"),"frames/"+image)
   assert.equal(await page.getAttribute("#inspect","href"),"layout.html#frames/"+image)
   assert.equal(await page.getAttribute("#replay","href"),"walkthrough.html#run-"+stop.key+"/"+stop.frame)
   for(const [j,name] of stop.frames.entries()){
     assert.equal(routes["#run-"+stop.key+"/"+(j+1)],name)
     screens++
   }
 }
 assert.equal(screens,report.stats.captures)
 assert(await page.locator("#next").isDisabled())
 await page.fill("#search","zzzz-absent")
 assert(await page.isVisible("#noMatch"))
 await page.click("#clear")
 await page.fill("#search","sealed")
 await page.click('#list a[href="#sealed"]')
 await page.waitForURL(/#sealed$/)
 await page.selectOption("#frame","1")
 await page.waitForURL(/#sealed\/1$/)
 await page.click("#later")
 await page.waitForURL(/#sealed\/2$/)
 await page.reload()
 assert.equal(await page.locator("#frame").inputValue(),"2")
 await page.click("#earlier")
 await page.waitForURL(/#sealed\/1$/)
 await page.click("#releaseLink")
 await page.waitForSelector("#rows tr")
 const rows=await page.locator("#rows tr").evaluateAll(rows=>rows.map(r=>({
    links:[...r.querySelectorAll('a')].map(a=>a.getAttribute("href")),
    gates:[...r.querySelectorAll("td")].slice(4).map(t=>t.textContent==="✓")
 })))
 assert.deepEqual(rows,report.gate_records.map(row=>({
    links:["walkthrough.html"+row.screen,row.receipt],gates:row.gates.map(g=>g.passed)
 })))
 const links=await page.locator('a[href]').evaluateAll(list=>list.map(a=>a.href))
 for(const path of links)assert.ok(path.startsWith('file:')&&existsSync(fileURLToPath(path)),path)
 await checkGates(page,tour,report)
 const tests=JSON.parse(readFileSync(new URL("tests.json",tour),"utf8"))
 const expected=Object.entries({...tests.suites,Python:tests.python_cases}).flatMap(
   ([suite,names])=>names.map(name=>[suite,name])
 )
 const byName=row=>row[0]+"/"+row[1]
 assert.deepEqual(guide.cases.map(row=>[row.suite,row.name]).map(byName).sort(),expected.map(byName).sort())
 await page.click("#testsLink")
 await page.waitForSelector("#cases .test")
 const sources=await page.locator("#cases .test").evaluateAll(t=>t.map(el=>[el.dataset.name,el.querySelector(".source").href]))
 assert.equal(sources.length,expected.length)
 const files=new Map()
 for(const [i,[name,href]] of sources.entries()){
   const row=guide.cases[i]
   assert.equal(name,row.name)
   assert.equal(href,new URL("../../../"+row.path,tour).href)
   if(!files.has(href))files.set(href,readFileSync(new URL(href),"utf8").split("\n"))
   const fn=name.split(row.suite==="Python"?".":"::").at(-1)
   assert.ok(files.get(href)[row.line-1].includes(fn+"("),name+" at "+row.path+" line "+row.line)
 }
 for(let n=1;n<=22;n++){
   await page.selectOption("#finding",String(n))
   await page.waitForURL(new RegExp("#tests/"+n+"$"))
   const group=guide.cases.filter(row=>row.findings.includes(n))
   assert.ok(group.length>0)
   assert.deepEqual(await page.locator("#cases .test").evaluateAll(t=>t.map(el=>el.dataset.name)),group.map(row=>row.name))
   assert.equal(await page.getAttribute("#summaryLink","href"),"#review-"+n)
   assert.equal(await page.getAttribute("#review-"+n+" .testsLink","href"),"#tests/"+n)
 }
 await page.selectOption("#finding","9")
 await page.fill("#testSearch","v24 scope_toggle")
 const previous="v24_adapt_scope_toggle_and_ship_manifest_and_printer_queue"
 assert.equal(await page.locator("#cases .test").count(),1)
 assert((await page.locator("#cases .test").getAttribute("data-name")).endsWith(previous))
 await page.fill("#testSearch","zzzz-absent")
 assert.match(await page.textContent("#caseInfo"),/No tests match/)
 await page.click("#resetTests")
 await page.selectOption("#suite","Python")
 assert.equal(await page.locator("#cases .test").count(),tests.python_tests)
 await page.fill("#testSearch","tools/test_launcher.py")
 assert.equal(await page.locator("#cases .test").count(),tests.python_cases.filter(name=>name.startsWith("test_launcher.")).length)
 await page.goto(tour+"#review-9")
 await page.click("#review-9 .testsLink")
 await page.waitForURL(/#tests\/9$/)
 assert.equal(await page.inputValue("#testSearch"),"")
 assert.equal(await page.inputValue("#suite"),"")
 assert.equal(await page.locator("#cases .test").count(),guide.cases.filter(row=>row.findings.includes(9)).length)
 console.log("Verified "+sources.length+" named tests, their source locations and the filters for all 22 findings")
 for(const width of [320,390,768,875,1080,1440]){
   await page.setViewportSize({width,height:840})
   for(const hash of ["release","review-9","tests/9","wrist","compact"]){
     await page.goto(tour+"#"+hash)
     await page.waitForFunction(key=>key==="release"?!document.querySelector("#release").hidden:
       key.startsWith("tests/")?!document.querySelector("#results").hidden&&document.querySelector("#finding").value==="9":
       key.startsWith("review-")?document.getElementById(key).open:document.querySelector("#list [aria-current=step]").hash==="#"+key,hash)
     assert(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1),hash+" at "+width)
   }
 }
 // An accelerated key repeat must not overload the browser history API.
 await page.goto(tour+"#hub")
 await page.waitForFunction(()=>document.querySelector("#list [aria-current=step]").hash==="#hub")
 await page.evaluate(()=>{
   const next=document.getElementById("next"),prev=document.getElementById("prev")
   for(let i=0;i<65;i++){
     next.click()
     if(document.getElementById("compact").value!=="intake")throw Error("Topic did not advance")
     prev.click()
     if(document.getElementById("compact").value!=="hub")throw Error("Topic did not return")
   }
   next.click()
 })
 await page.waitForURL(/#intake$/)
 await page.reload()
 assert.equal(await page.inputValue("#compact"),"intake")
 console.log("Verified "+guide.stops.length+" guided topics, "+screens+" frame links, 22 findings and "+rows.length+" release records")
}

async function checkDispatch(page,url,scenario="dispatch"){
 const one=scenario==="dispatch-one"
 const replay=new URL(scenario+".html",url)
 await page.setViewportSize({width:1440,height:900})
 await page.goto(replay.href+"#cnc")
 const record=JSON.parse(readFileSync(new URL(scenario+".json",url),"utf8"))
 const data=await page.locator("#data").evaluate(el=>JSON.parse(el.textContent))
 const manifest=JSON.parse(readFileSync(new URL(scenario+"/manifest.json",url),"utf8"))
 assert.deepEqual(data,{...record,fit:manifest.release_gates[3]})
 const count=one?7:9
 assert.equal(await page.locator("#steps li").count(),count)
 assert.equal(data.queue.length,one?1:2)
 assert.equal(await page.getAttribute("#other","href"),(one?"dispatch":"dispatch-one")+".html#blocked")
 assert(await page.locator("#prev").isDisabled())
 for(const [i,key] of Object.keys(data.screens).entries()){
   if(i)await page.keyboard.press("ArrowRight")
   await page.waitForFunction(key=>document.querySelector("#steps [aria-current=step]").hash==="#"+key,key)
   const image=await page.locator("#shot").evaluate(async el=>{await el.decode();return el.src})
   assert.equal(image,new URL(scenario+"/"+key+".png",url).href)
   assert.equal(image,await page.locator("#original").evaluate(a=>a.href))
   assert.equal(await page.textContent("#counter"),"Step "+(i+1)+" of "+count)
 }
 await page.click("details summary")
 assert(await page.locator("#next").isDisabled())
 await page.click("#prev")
 await page.waitForURL(one?/#blocked$/:/#alpha$/)
 await page.click("#next")
 await page.waitForURL(one?/#alpha$/:/#unicode$/)
 const receipts=await page.textContent("#evidence")
 for(const [i,job] of data.queue.entries()){
   assert(receipts.includes(job.job_id)&&receipts.includes(job.file_sha256))
   const row=await page.locator(".job").nth(i+1).textContent()
   assert(row.includes(job.file_path.split("/").pop())&&row.includes(job.layer_count+" layers"))
 }
 for(const width of [320,390,768,950,1050,1440]){
   await page.setViewportSize({width,height:840})
   for(const hash of one?["blocked","alpha"]:["blocked","alpha","unicode"]){
     await page.click('.job[href="#'+hash+'"]')
     await page.waitForFunction(key=>document.querySelector("#steps [aria-current=step]").hash==="#"+key,hash)
     assert(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1),"Dispatch at "+width)
   }
 }
 for(const href of await page.locator("a[href]").evaluateAll(list=>list.map(a=>a.href))){
   assert.ok(href.startsWith("file:")&&existsSync(fileURLToPath(href)),href)
 }
 await page.click("#other")
 await page.waitForURL(/#blocked$/)
 await page.waitForSelector('.job[aria-current=step][href="#blocked"]')
 assert.equal(await page.locator(".job").count(),one?3:2)
 console.log("Verified "+count+" dispatch screens, the refused CNC member and "+data.queue.length+" virtual receipt(s)")
}

async function checkRepairs(page, url) {
 const gallery=new URL("regressions.html",url)
 await page.goto(gallery.href+"#lot")
 const {results}=await page.locator("#data").evaluate(el=>JSON.parse(el.textContent))
 assert.equal(await page.locator("nav a").count(),11)
 assert.equal(Object.keys(results).length,20)
 let frames=0
 for(const [name,run] of Object.entries(results)){
   for(const [i,key] of Object.keys(run.screens).entries()){
     const frame=name+"--"+key+".png"
     await page.goto(gallery.href+"#"+name+"/"+(i+1))
     await page.waitForFunction(frame=>document.querySelector("#shot").src.endsWith("/"+frame),frame)
     const href=await page.locator("#shot").evaluate(async img=>{await img.decode();return img.src})
     assert.equal(href,await page.locator("#original").evaluate(a=>a.href))
     assert.equal(JSON.parse(await page.textContent("#details")).screen.sha256,run.screens[key].sha256)
     assert.equal(await page.locator("#frame").inputValue(),String(i))
     frames++
   }
 }
 assert.equal(frames,57)
 await page.setViewportSize({width:1350,height:880})
 await page.click('nav a[href="#lot"]')
 await page.getByRole('button',{name:'Direct file'}).click()
 await page.click("#prev")
 await page.waitForURL(/#direct\/2$/)
 await page.keyboard.press("ArrowRight")
 await page.waitForURL(/#direct\/3$/)
 for(const width of [320,390,768,960,1350]){
   await page.setViewportSize({width,height:800})
   for(const name of ["lot","oversize","custom","moldcli","aliasjson","missing"]){
     await page.goto(gallery.href+"#"+name)
     await page.waitForFunction(name=>document.querySelector("#shot").src.includes("/"+name+"--"),name)
     await page.locator("#shot").evaluate(img=>img.decode())
     assert(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1),name+" width "+width)
   }
 }
 console.log("Decoded "+frames+" repair screens and checked navigation, evidence and narrow layouts")
}

async function checkMcp(page, url) {
 const audit=new URL("mcp.html",url)
 const report=JSON.parse(readFileSync(new URL("mcp.json",url),"utf8"))
 await page.setViewportSize({width:1350,height:880})
 await page.goto(audit.href+"#printer_dispatch_job")
 const embedded=JSON.parse(await page.textContent("#data"))
 assert.deepEqual(embedded.exchanges,report.exchanges)
 assert.equal(await page.locator("#tools a").count(),65)
 assert.equal(await page.textContent("#result"),"virtual_queue")
 for(const tool of report.tools){
   const records=report.exchanges.filter(c=>c.tool===tool.name)
   assert(records.length)
   for(const [index,row] of records.entries()){
     await page.goto(audit.href+"#"+tool.name+"/"+(index+1))
     await page.waitForFunction(id=>document.querySelector("#call").textContent==="Request #"+id,row.id)
     assert.equal(await page.textContent("#name"),tool.name)
     assert.equal(await page.textContent("#description"),tool.description)
     assert.equal(await page.locator("#calls a").count(),records.length)
     assert.equal(await page.textContent("#status"),row.rejected?"EXPECTED REFUSAL":"CHECKED RESULT")
     assert.deepEqual(JSON.parse(await page.textContent("#arguments")),row.arguments)
     assert.deepEqual(JSON.parse(await page.textContent("#schema")),tool.inputSchema)
     const response=await page.textContent("#reply")
     // The viewer uses browser JSON formatting, which prints -0 as 0. Check
     // the unformatted values above and the entire displayed text here.
     assert.equal(response,typeof row.result==="string"?row.result:JSON.stringify(row.result,null,2))
   }
 }
 await page.check("#refusals")
 assert.equal(await page.locator("#tools a").count(),9)
 assert.equal(report.exchanges.filter(row=>row.rejected).length,20)
 assert.equal(report.protection.before,report.protection.after)
 assert.equal(report.protection.corrupt_history_unchanged,true)
 await page.fill("#search","max_bytes")
 assert.equal(await page.locator("#tools a").count(),1)
 await page.press("#search","Enter")
 await page.waitForURL(/#fs_read$/)
 await page.click("#calls a.rejected")
 await page.waitForURL(/#fs_read\/2$/)
 await page.waitForFunction(()=>document.querySelector("#status").textContent==="EXPECTED REFUSAL")
 assert.match(await page.textContent("#reply"),/at least 64/)
 await page.fill("#search","no-such-tool")
 assert.equal(await page.locator("#tools a").count(),0)
 await page.fill("#search","")
 await page.uncheck("#refusals")
 await page.click("details summary")
 for(const width of [320,390,768,900,1440]){
   await page.setViewportSize({width,height:830})
   for(const key of ["printer_send_and_start/1","mold_simulate_warpage_fea","assembly_monte_carlo_yield","fs_write/8","project_lifecycle_op/4"]){
     await page.goto(audit.href+"#"+key)
     await page.waitForFunction(name=>document.querySelector("#name").textContent===name,key.split("/")[0])
     assert(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1),key+" at "+width)
   }
 }
 assert.match(await page.textContent("#integrity"),/preserved the damaged file/)
 console.log("Verified all "+report.tools.length+" MCP tools and "+report.exchanges.length+" requests and replies")
}

async function checkViewportColors(page, url){
 const layout=JSON.parse(readFileSync(new URL("layout.json",url),"utf8"))
 const listed=[0x28282a,0x2f2f32,0x36363a,0x3f3f42,0x2a2a2d]
 for(const file of ["443-default.png","444-two-panes.png","318-canvas.png"]){
   const key="frames/"+file
   const nodes=layout[key].nodes.filter(n=>n.id==="viewport_3d")
   assert.equal(nodes.length,1,key)
   // Decode bytes without loading a separate origin or relaxing the report's file-only CSP.
   const src=readFileSync(new URL(key,url)).toString("base64")
   const counts=await page.evaluate(async({src,bounds,palette})=>{
     const bytes=Uint8Array.from(atob(src),c=>c.charCodeAt(0))
     const img=await createImageBitmap(new Blob([bytes],{type:"image/png"}))
     const [x,y,w,h]=bounds
     if(!bounds.every(Number.isInteger)||x<0||y<0||x+w>img.width||y+h>img.height)
       throw Error("Viewport lies outside the frame")
     const canvas=document.createElement("canvas")
     canvas.width=w
     canvas.height=h
     const ctx=canvas.getContext("2d")
     ctx.drawImage(img,x,y,w,h,0,0,w,h)
     img.close()
     const rgba=ctx.getImageData(0,0,w,h).data
     const bins=palette.map(()=>0)
     for(let i=0;i<rgba.length;i+=4){
       if(rgba[i+3]!==255)continue
       const index=palette.indexOf((rgba[i]<<16)|(rgba[i+1]<<8)|rgba[i+2])
       if(index>=0)bins[index]++
     }
     return {pixels:w*h,bins}
   },{src,bounds:nodes[0].bounds,palette:[0x25262b,...listed]})
   assert.ok(counts.bins[0]>counts.pixels/2,key+" background changed")
   assert.deepEqual(counts.bins.slice(1),listed.map(()=>0),key+" ADR-01 colors changed")
   console.log(key,"#25262b",counts.bins[0],"/",counts.pixels)
 }
}
;(async()=>{
 const engine=process.env.PLAYWRIGHT_BROWSER || 'chromium'
 assert(['chromium','firefox','webkit'].includes(engine),'Unknown PLAYWRIGHT_BROWSER '+engine)
 const options={headless:true}
 if(engine==='chromium'){
   options.executablePath=process.env.CHROMIUM_EXECUTABLE
   options.args=['--disable-background-networking','--disable-extensions','--disable-default-apps','--no-first-run']
 }
 const browser=await playwright[engine].launch(options)
 console.log('Offline walkthrough in',engine,browser.version())
 try{
 const page=await browser.newPage({viewport:{width:1540,height:970}})
 const errors=[]
 page.on('pageerror',e=>errors.push(String(e)))
 page.on('console',msg=>{if(msg.type()==='error')errors.push(msg.text())})
 await page.route(/^https?:/, r=>r.abort())
 // The previous image may still be current when a control changes src.
 // Wait for this request to finish before asking the browser to decode it.
 await page.addInitScript(()=>{
   window.decodeFrame=async img=>{
     const requested=img.src
     if(!img.complete||img.currentSrc!==requested){
       await new Promise((resolve,reject)=>{
         const done=()=>{
           clearTimeout(timer)
           img.removeEventListener("load",done)
           img.removeEventListener("error",done)
           if(img.currentSrc===requested&&img.complete&&img.naturalWidth)resolve()
           else reject(Error("Frame failed to load "+requested))
         }
         const timer=setTimeout(done,15000)
         img.addEventListener("load",done)
         img.addEventListener("error",done)
       })
     }
     try{await img.decode()}catch(e){throw Error("Cannot decode "+requested+" · "+e.message)}
     if(img.currentSrc!==requested||!img.naturalWidth)throw Error("Wrong image for "+requested)
   }
 })
 const url=pathToFileURL(process.argv[2] || join(__dirname,'walkthrough.html')).href
 await page.goto(url+'#SS-46')
 assert.equal(await page.locator('nav a').count(),58)
 await page.click('#panel figure:last-child .picks button:last-child')
 await page.locator('#panel figure:last-child img').evaluate(i=>i.decode())
 assert.match(await page.locator('#panel figure:last-child img').getAttribute('src'),/542-virtual-return/)
 await page.selectOption('#filter','P0')
 assert.equal(await page.locator('nav a').count(),await page.evaluate(()=>data.findings.filter(d=>d.priority==='P0').length))
 await page.fill('#search','wrongsearchhere')
 assert.equal(await page.locator('nav a').count(),0)
 await page.fill('#search','plate')
 assert.ok(await page.locator('nav a').count()>0)
 await page.fill('#search','')
 await page.click('#adrs')
 assert.equal(await page.locator('nav a').count(),24)
 await page.locator('nav a[href="#ADR-14"]').click()
 await page.locator('#panel h1').getByText('Direct print and verification').waitFor({timeout:4000})
 await page.locator('#panel a[href="#SS-46"]').click()
 await page.locator('#panel h1').getByText("Virtual dispatch").waitFor({timeout:3000})
 assert.equal(await page.locator('nav a').count(),58)
 await page.click('#runs')
 await page.waitForFunction(()=>location.hash==="#run-hub"&&document.querySelector(".screen-nav"))
 assert.equal(await page.locator('nav a').count(),53)
 await page.locator('nav a[href="#run-wrist"]').click()
 await page.waitForFunction(()=>document.querySelector('.scene img')?.src.endsWith('619-wrist-blocked.png'))
 for(const [index,name] of [[1,'619b-shoulder'],[14,'619a-wrist-roll'],[7,'624a-finger-cancelled'],[12,'628a-finger-detail'],[13,'628b-finger-exposed']]){
   await page.selectOption('.screen-nav select',String(index))
   await page.waitForFunction(name=>document.querySelector('.scene img')?.src.endsWith(name+'.png'),name)
 }
 await page.locator('nav a[href="#run-oversized"]').click()
 await page.waitForFunction(()=>document.querySelector('.scene img')?.src.endsWith('629-over-failed.png'))
 await page.selectOption('#filter','Engineering')
 assert.ok(await page.locator('nav a').count()>8)
 await page.locator('nav a[href="#run-study"]').click()
 await page.waitForFunction(()=>document.querySelector(".screen-nav select").options.length>=35)
 await page.selectOption('.screen-nav select','5')
 assert.equal(await page.evaluate(()=>location.hash),'#run-study/6')
 await page.reload()
 assert.equal(await page.locator('.screen-nav select').inputValue(),'5')
 await page.keyboard.press("ArrowRight")
 assert.equal(await page.locator('.screen-nav select').inputValue(),'6')
 await page.keyboard.press("ArrowLeft")
 assert.equal(await page.locator('.screen-nav select').inputValue(),'5')
 await page.getByRole("button",{name:"Previous screen"}).click()
 assert.equal(await page.locator('.screen-nav select').inputValue(),'4')
 await page.locator('#panel details summary').first().click()
 assert.match(await page.locator('#panel pre').first().textContent(), /M02_bottom_shell/)
 await page.fill('#search','holder')
 assert.ok(await page.locator('nav a[href="#run-milling_holder"]').count())
 await page.click("#starts")
 assert.equal(await page.locator("nav a").count(),34)
 await page.selectOption("#filter","Repeated action")
 assert.equal(await page.locator("nav a").count(),4)
 await page.locator('nav a[href="#E13"]').click()
 await page.locator("#panel figure:last-child .picks button:last-child").click()
 await page.locator("#panel figure:last-child img").evaluate(i=>i.decode())
 assert.match(await page.locator("#panel figure:last-child img").getAttribute("src"),/startup\/E13resume/)
 await page.locator('#panel a[href="#SS-55"]').click()
 await page.locator('#panel figure:first-child button[title="D14.png"]').click()
 assert.match(await page.locator('#panel figure:last-child img').getAttribute("src"),/startup\/D14/)
 await page.locator('#panel figure:last-child button[title="D16.png"]').click()
 assert.match(await page.locator('#panel figure:first-child img').getAttribute("src"),/review\/studio-v3\/frames\/D16/)
 await page.locator('#panel a[href="#D14"]').click()
 await page.locator("#panel details summary").first().click()
 assert.match(await page.locator("#panel details pre").first().textContent(), /tools\/list/)
 await page.goto(url+'#SS-57')
 await page.locator('.measures').getByText('P05 ·').click({timeout:3000})
 assert.match(await page.locator('.compare figure:first-child img').getAttribute('src'),/frames\/F05.png$/)
 assert.match(await page.locator('.compare figure:last-child img').getAttribute('src'),/dimensions\/P05b.png$/)
 await page.locator('.measures').getByText('F02 ·').click()
 assert.match(await page.locator('.compare figure:last-child img').getAttribute('src'),/dimensions\/F02.png$/)
 await page.goto(url+'#SS-58')
 await page.locator('.compare figure:last-child button[title="F07.png"]').click()
 assert.match(await page.locator('.compare figure:first-child img').getAttribute('src'),/frames\/F07.png$/)
 await page.locator('.compare figure:last-child button[title="Q01a.png"]').click()
 assert.match(await page.locator('.compare figure:first-child img').getAttribute('src'),/frames\/G01.png$/)
 const hashes=await page.locator('.measures code').allTextContents()
 assert.equal(hashes.length,9)
 assert.equal(hashes[0],hashes[3])
 assert.notEqual(hashes[1],hashes[4])
 assert.equal(hashes[4],hashes[7])
 assert.equal(hashes[5],hashes[8])
 await page.goto(url+'#ADR-24')
 const gates=page.locator('#panel .gates')
 await gates.waitFor()
 assert.equal(await gates.locator('tr').count(),7)
 assert.equal(await gates.locator('td[aria-label]').count(),48)
 assert.equal(await gates.locator('td[aria-label$="Unresolved"]').count(),10)
 for(const [i,row] of (await page.evaluate(()=>data.cases)).entries()){
   const scores=gates.locator('tr').nth(i+1).locator('td:nth-child(4) a')
   assert.deepEqual(await scores.evaluateAll(a=>a.map(l=>l.hash)), [row.before,row.screen].filter(Boolean))
 }
 await gates.getByText("Mechanical bracket").click()
 await page.waitForFunction(()=>document.querySelector('.scene img')?.src.endsWith("613-mach-adjusted-draft.png"))
 await page.goto(url+'#ADR-08')
 await page.locator('#panel .gates').getByText("5/8").click({timeout:3000})
 await page.waitForFunction(()=>document.querySelector('.scene img')?.src.endsWith("171-mach-issued.png"))
 const result=await page.evaluate(async()=>{
   const refs=new Set(Array.from(document.querySelectorAll("header a,footer a"),a=>a.href))
   let count=0, pairs=0
   for(const d of data.findings.concat(data.decisions,data.starts)) {
     expanded(d)
     document.querySelectorAll('#panel a').forEach(a=>refs.add(a.href))
     if(d.comparisons){
       const spec=document.querySelector('#panel .spec pre').textContent
       if(!spec.startsWith("### "+d.id))throw Error("Missing original text for "+d.id)
       const sources=d.implementation, nodes=[...document.querySelectorAll('#panel .source-map a')]
       const entries=sources.code.concat(sources.tests)
       if(!sources.code.length||!sources.tests.length||!sources.scope||nodes.length!==entries.length)
         throw Error("Missing implementation map for "+d.id)
       for(const [i,e] of entries.entries()){
         if(nodes[i].getAttribute("href")!=="../../../"+e.path+"#L"+e.line||
           !nodes[i].textContent.includes(e.name))throw Error("Bad implementation link "+e.name)
       }
       const sections=document.querySelectorAll('#panel .design-set .compare')
       if(sections.length!==d.comparisons.length)throw Error("Incomplete design list for "+d.id)
       for(const [i,section] of Array.from(sections).entries()){
         const pair=d.comparisons[i],images=[...section.querySelectorAll('img')]
         if(images.length!==2||!images[0].src.endsWith('/ux/ld/'+pair.reference)
             ||!images[1].src.endsWith('/frames/'+pair.frame))throw Error("Missing comparison "+pair.code)
         await Promise.all(images.map(img=>decodeFrame(img)))
         const [id,num]=pair.route.substring(1).split("/")
         const record=data.runs.find(x=>x.id===id)
         if(Object.keys(record.frames)[Number(num)-1]!==pair.frame)throw Error("Wrong frame link "+pair.code)
         pairs++
       }
     }
     for(const b of document.querySelectorAll('#panel .picks button')){
       b.click()
       const img=b.closest('figure').querySelector('img')
       await decodeFrame(img)
       if(img.naturalWidth<=0)throw Error(img.src)
       count++
     }
   }
   const receipts=new Set()
   let scenes=0, events=0
   for(const d of data.runs){
     expanded(d)
     document.querySelectorAll('#panel a').forEach(a=>refs.add(a.href))
     for(const m of (d.manifests||[])){
       const links=[...document.querySelectorAll("#panel a")]
       if(!links.some(a=>a.hash===m.screen)||!links.some(a=>a.href.endsWith(m.receipt)))
         throw Error("Missing receipt or publication screen for "+d.key)
       receipts.add(m.receipt)
     }
     const sel=document.querySelector('.screen-nav select'),img=document.querySelector('.scene img')
     if(sel.options.length!==Object.keys(d.frames).length)throw Error("selector count")
     for(const [idx,[frame,dims]] of Object.entries(d.frames).entries()){
       sel.selectedIndex=idx
       sel.dispatchEvent(new Event('change'))
       await decodeFrame(img)
       if(!img.src.endsWith('/'+frame)||img.naturalWidth!==dims[0]||img.naturalHeight!==dims[1])throw Error(img.src)
       ++scenes
     }
     events+=d.events
   }
   if(scenes!==data.stats.captures||events!==data.stats.actions||data.runs.length!==data.stats.scenarios)
     throw Error("Scenario statistics do not match the report")
   if(receipts.size!==data.stats.packages)throw Error("Incorrect manifest count")
   return {count,pairs,scenes,events,receipts:receipts.size,links:Array.from(refs)}
 })
 assert.ok(result.links.every(url=>url.startsWith("file:")))
 const missing=result.links.filter(p=>!existsSync(fileURLToPath(p)))
 assert.equal(result.pairs,31)
 console.log({designs:result.pairs,screens:result.count,scenes:result.scenes,events:result.events,receipts:result.receipts,links:result.links.length,errors:errors.slice(0,3),missing:missing.slice(0,5)})
 assert.deepEqual(missing,[])
 // A burst of step changes must leave a reloadable bookmark for the last one.
 const last=await page.evaluate(()=>{
   const run=data.runs.at(-1),frames=Object.keys(run.frames)
   return {hash:"#"+run.id+"/"+frames.length,file:frames.at(-1)}
 })
 await page.waitForFunction(hash=>location.hash===hash,last.hash)
 await page.reload()
 await page.locator(".scene img").evaluate(img=>decodeFrame(img))
 assert.equal(await page.locator(".scene img").getAttribute("src"),new URL("frames/"+last.file,url).href)
 await page.goto(new URL("handoff.html",url).href)
 const report=await page.locator("#data").evaluate(el=>JSON.parse(el.textContent))
 assert.equal(report.stats.scenarios,53)
 assert.equal(report.stats.layout.clipped,0)
 assert.equal(report.stats.layout.frames,report.stats.captures+40+33+6)
 assert.equal(report.target.mode,"read-only")
 assert.deepEqual(await page.locator("#runCounts tbody td:nth-child(4)").allTextContents(),
                   ["678","691",String(report.stats.captures)])
 assert.equal(report.history.overlap.changed,23)
 assert.equal(report.history.overlap.added,3)
 assert.equal(report.history.previous-report.history.sampled,155)
 assert.equal(await page.locator("#historyPaths li").count(),26)
 assert.equal(await page.locator("#historyPaths").getByText("新增",{exact:true}).count(),3)
 assert.equal(report.target.deployed,false)
 assert.equal(report.target.candidate.rehearsed,false)
 assert.notEqual(report.target.candidate.implementation_sha256, report.target.implementation_sha256)
 for(const key of ["canonical","mirror"]){
   const r=report.target.candidate[key]
   assert.equal(r.same+r.different+r.absent+r.unknown,r.total)
   assert.ok(r.unknown>0)
 }
 assert.equal(report.partial.length,4)
 assert.equal(await page.locator("#blockers a").count(),4)
 assert.equal(await page.locator("#cases tbody tr").count(),6)
 assert.equal(await page.locator("#cases .miss").count(),10)
 assert.equal(report.comparisons.length,31)
 assert.equal(new Set(report.comparisons.map(p=>p.adr)).size,24)
 assert.equal(Object.keys(report.implementation).length,24)
 assert.equal(await page.locator('#pairSelect option').count(),31)
 await page.click("#pairCode summary")
 for(const p of report.comparisons){
   await page.selectOption('#pairSelect',p.code)
   assert.equal(await page.locator("#pairChecks").getAttribute("href"),"adr.html#"+p.adr)
   const details=report.implementation[p.adr]
   assert.equal(await page.textContent('#pairScope'),details.scope)
   const anchors=await page.locator('#codeList a').evaluateAll(nodes=>nodes.map(a=>a.getAttribute("href")))
   assert.deepEqual(anchors,[...details.code,...details.tests].map(e=>"../../../"+e.path+"#L"+e.line))
   const actual=await page.evaluate(async()=>{
     const images=[...document.querySelectorAll(".pair-grid img")]
     await Promise.all(images.map(img=>decodeFrame(img)))
     return [images[0].getAttribute("src"),images[1].getAttribute("src"),
       document.querySelector('#pairRun').getAttribute("href"),document.querySelector('#pairNote').textContent,
       document.querySelector("#pairStatus").dataset.level]
   })
   assert.deepEqual(actual,["../../ux/ld/"+p.reference,"frames/"+p.frame,"walkthrough.html"+p.route,p.review_zh,p.status])
 }
 await page.click("#pairCode summary")
 await page.click('#pairNext')
 assert.equal(await page.inputValue('#pairSelect'),'LD-01')
 await page.click('#pairBack')
 assert.equal(await page.inputValue('#pairSelect'),'LD-24')
 await page.goto(new URL("handoff.html#LD-15B",url).href)
 await page.waitForFunction(()=>document.querySelector("#pairSelect")?.value==="LD-15B")
 await page.reload()
 await page.waitForFunction(()=>document.querySelector("#testImage")?.src.endsWith("628a-finger-detail.png"))
 assert.match(await page.getAttribute("#pairRun","href"),/#run-wrist\/13$/)
 const stepButtons=page.locator("#steps button")
 assert.equal(await stepButtons.count(),8)
 const inspector=await browser.newPage()
 inspector.on('pageerror',e=>errors.push(String(e)))
 await inspector.route(/^https?:/,r=>r.abort())
 for(let index=0;index<8;index++){
   await stepButtons.nth(index).click()
   const frame=await page.locator("#scene").evaluate(async img=>{await img.decode();return img.src})
   assert.equal(frame,await page.locator("#original").evaluate(a=>a.href))
   await inspector.goto(await page.locator("#at").evaluate(a=>a.href))
   await inspector.waitForFunction(frame=>document.querySelector(".scene img")?.src===frame,frame)
 }
 await inspector.close()
 for(const key of ["all_profiles_s","first_preview_s"]){
   await page.click('#timingSelect [data-key="'+key+'"]')
   const values=await page.locator('#timings b').allTextContents()
   assert.deepEqual(values,["serial","default"].map(mode=>report.timing.median_s[mode][key].toFixed(2)+" s"))
 }
 await page.click("#paths summary")
 assert.equal(await page.locator("#measurements tbody tr").count(),report.timing.samples.length)
 for(const key of ["wrist_refusal_s","engine_ready_s"])
   assert((await page.textContent("#wristStart")).includes(report.timing.median_s.default[key].toFixed(2)+" s"))
 assert.equal(await page.locator("#profiles code").count(),3)
 const water=JSON.parse(readFileSync(new URL("materials.json",url),"utf8")).water_boundary.cases
 assert.deepEqual(water,report.materials.water.cases)
 assert.equal(await page.locator("#cool tbody tr").count(),5)
 for(const [key,pair] of Object.entries(water)){
   const a=pair.straight,b=pair.conformal
   const delta=Math.round(b.cooling_s*100)-Math.round(a.cooling_s*100)
   assert.equal(Math.sign(delta),key==="slow"?1:-1,"Cooling trend changed for "+key)
   const button=page.locator('#cool button[data-case="'+key+'"]')
   await button.click()
   const cells=await button.evaluate(btn=>[...btn.closest('tr').cells].slice(1).map(c=>c.textContent))
   assert.deepEqual(cells,[String(a.inlet_c),String(a.flow_lpm),a.cooling_s.toFixed(2),b.cooling_s.toFixed(2)])
   const detail=await page.locator("#coolDetail").innerText()
   assert(detail.includes((delta>0?"慢 ":"快 ")+(Math.abs(delta)/100).toFixed(2)+" s"))
   assert(detail.includes(b.outlet_c.toFixed(2)+" °C 和 "+a.outlet_c.toFixed(2)+" °C"))
 }
 for(const link of await page.locator("a[href]").evaluateAll(links=>links.map(a=>a.href))){
   const href=new URL(link)
   assert.equal(href.protocol,"file:")
   assert.ok(existsSync(fileURLToPath(href)),link)
 }
 for(const width of [1440,1050,800,440,390,320]){
   await page.setViewportSize({width,height:880})
   const overflow=await page.evaluate(()=>[document.documentElement,...document.querySelectorAll(".box,.stats,table,td,th")]
     .filter(el=>el.clientWidth>1&&el.scrollWidth>el.clientWidth+3).map(el=>el.id||el.tagName))
   assert.deepEqual(overflow,[],width+"px handoff")
 }
 const gateSelect=page.locator("#gatePick")
 assert.equal(await gateSelect.locator("option").count(),report.stats.packages)
 for(const [i,c] of report.cases.entries()){
   await page.locator(".gateOpen").nth(i).click()
   assert(await page.locator("#gateDetails").evaluate(d=>d.open))
   assert.equal(await page.locator("#gateList>div").count(),8)
   assert.equal(await page.locator('#gateList>div[data-status="open"]').count(),c.failed.length)
   assert.equal(await page.locator("#gateSource").getAttribute("href"),c.receipt)
   assert.equal(await page.locator("#gateReplay").getAttribute("href"),"walkthrough.html"+c.screen)
   const fit=await page.locator("#gateList>div:nth-child(4) p").innerText()
   if(i===0)assert.match(fit,/尚无可用数值/)
   if(i===1)assert.match(fit,/1\.42 mm.*0\.50 mm[^\n]*\n抽样通过 0 \/ 1000 次/)
   if(i===2)assert.match(fit,/1\.39 mm.*0\.50 mm[^\n]*\n抽样通过 994 \/ 1000 次/)
 }
 const verified=new Set()
 for(const revision of await gateSelect.locator("option").evaluateAll(ns=>ns.map(n=>n.value))){
   await gateSelect.selectOption(revision)
   await page.waitForURL(url=>url.hash==="#receipt-"+revision)
   const file=new URL(await page.locator("#gateSource").getAttribute("href"),url)
   assert.equal(file.protocol,'file:')
   const source=JSON.parse(require("node:fs").readFileSync(file,"utf8"))
   assert.equal(source.revision,revision)
   const record=report.gate_records.find(r=>r.revision===revision)
   assert.equal(await page.getAttribute("#gateInspect","href"),"layout.html#frames/"+record.capture+"/lbl_receipt_1")
   assert.equal(await page.getAttribute("#gateReplay","href"),"walkthrough.html"+record.screen)
   assert.equal(await page.locator('#gateList>div[data-status="pass"]').count(),source.release_gates_passed)
   const checks=await page.locator("#gateList pre").evaluateAll(ns=>ns.map(n=>JSON.parse(n.textContent)))
   assert.deepEqual(checks,source.release_gates)
   const text=await page.locator("#gateList").innerText()
   assert.doesNotMatch(text,/\bNaN\b|undefined|\[object Object\]/)
   verified.add(revision)
 }
 assert.equal(verified.size,report.stats.packages)
 const selection=await gateSelect.inputValue()
 await page.reload()
 assert.equal(await gateSelect.inputValue(),selection)
 assert(await page.locator("#gateDetails").evaluate(d=>d.open))
 for(const width of [320,390,768,1024,1440]){
   await page.setViewportSize({width,height:850})
   const problems=await page.evaluate(()=>{
     const bad=[]
     for(const row of data.gate_records){
       choosePackage(row)
       const section=document.getElementById("gateDetails")
       section.querySelectorAll("details").forEach(el=>el.open=true)
       if(section.scrollWidth>section.clientWidth+2)bad.push(row.revision)
     }
     return bad
   })
   assert.deepEqual(problems,[],width+"px release details")
 }
 await page.setViewportSize({width:1440,height:946})
 await page.locator(".gateOpen").nth(2).click()
 await page.locator("#gateList summary").nth(3).click()
 assert(await page.locator("#gateList pre").nth(3).isVisible())
 assert.deepEqual(errors,[])
 await page.goto(url+'#SS-43')
 await page.setViewportSize({width:390,height:850})
 await page.reload()
 const dims=await page.evaluate(()=>[document.documentElement.scrollWidth,document.documentElement.clientWidth])
 assert.equal(dims[0],dims[1])
 for(const width of [320,390,768,1024,1440]){
   await page.setViewportSize({width,height:840})
   const overflow=await page.evaluate(()=>{
     const tooWide=[]
     for(const d of data.runs.concat(data.findings,data.decisions,data.starts)){
       expanded(d)
       const w=document.documentElement
       if(w.scrollWidth>w.clientWidth+1)tooWide.push([d.id,w.clientWidth,w.scrollWidth])
     }
     return tooWide
   })
   if(overflow.length)throw Error("Overflow at "+width+" "+JSON.stringify(overflow.slice(0,5)))
 }
 const adrURL=new URL("adr.html",url)
 await page.goto(adrURL.href+"#ADR-11")
 assert.equal(await page.inputValue("#group"),"ADR-11")
 assert.equal(await page.locator("#list button").count(),6)
 await page.locator("#list button").filter({hasText:"项目中心"}).click()
 assert.match(page.url(),/#L249$/)
 await page.click("#picks button:nth-child(2)")
 await page.locator("#shot").evaluate(img=>img.decode())
 assert.match(await page.textContent("#file"),/633-hub-next/)
 await page.reload()
 assert.match(await page.textContent("#file"),/633-hub-next/)
 await page.click("#next")
 assert.match(await page.textContent("#key"),/L250/)
 await page.click("#prev")
 assert.match(await page.textContent("#key"),/L249/)
 await page.getByRole("button",{name:/^实现差异/}).click()
 assert.equal(await page.locator("#list button").count(),report.stats.requirements.assessments["实现差异"])
 await page.fill("#q","no-matching-decision")
 assert(await page.isVisible("#empty"))
 assert(!(await page.isVisible("#item")))
 await page.click("#reset")
 await page.fill("#q","628a-finger")
 assert.match(await page.textContent("#key"),/L304/)
 await page.click("#reset")
 const mapped=await page.evaluate(async()=>{
   const seen=new Set(),mapping={},links=[]
   for(const [i,r] of items.entries()){
     display(r,0,false)
     if(document.getElementById("note").textContent!==r.observation ||
       !document.getElementById("key").textContent.endsWith("L"+r.line))throw Error("Wrong decision "+i)
     for(const [j,c] of r.captures.entries()){
       shot(j,false)
       const img=document.getElementById("shot")
       if(img.getAttribute("src")!=="frames/"+c.frame||
         document.getElementById("replay").getAttribute("href")!=="walkthrough.html"+c.route||
         document.getElementById("bounds").getAttribute("href")!=="layout.html#frames/"+c.frame+"/"+c.control)
         throw Error("Wrong frame or widget at L"+r.line)
       const receipt=document.getElementById("revision")
       if(c.revision){
         if(receipt.hidden||receipt.getAttribute("href")!=="handoff.html#receipt-"+c.revision||
             !receipt.textContent.includes(c.passed+"/8"))throw Error("Wrong receipt at L"+r.line)
       }else if(!receipt.hidden||receipt.hasAttribute("href"))throw Error("Stale receipt at L"+r.line)
       links.push(c)
       if(!seen.has(c.frame))await decodeFrame(img)
       seen.add(c.frame)
       mapping[c.route]=c.frame
     }
   }
   return {map:mapping,count:items.length,frames:seen.size,links}
 })
 assert.equal(mapped.count,report.stats.requirements.clauses)
 assert.equal(mapped.frames,report.stats.requirements.captures)
 assert.equal(mapped.links.length,report.stats.requirements.links)
 for(const c of mapped.links.filter(c=>c.revision)){
   const gate=report.gate_records.find(x=>x.revision===c.revision)
   assert(gate&&gate.screen===c.route&&gate.passed===c.passed,c.frame+" is linked to another manifest")
 }
 await page.goto(adrURL.href+"#L433/3")
 await page.waitForFunction(()=>document.getElementById("file")?.textContent==="618-module-draft.png")
 assert.match(await page.textContent("#revision"),/7\/8/)
 const adjusted=await page.getAttribute("#revision","href")
 await page.click("#revision")
 await page.waitForFunction(()=>document.querySelector("#gateDetails")?.open)
 assert.equal(await gateSelect.inputValue(),adjusted.split("#receipt-")[1])
 await page.goto(adrURL.href+"#L415/2")
 await page.waitForFunction(()=>document.getElementById("file")?.textContent==="171-mach-issued.png")
 await page.click("#bounds")
 await page.waitForFunction(()=>document.getElementById("picked")?.textContent==="lbl_ship_yield_cost")
 assert.match(await page.textContent("#message"),/956\/1000/)
 await page.goto(adrURL.href+"#L127")
 for(const width of [320,390,768,1024,1440]){
   await page.setViewportSize({width,height:840})
   const issues=await page.evaluate(()=>{
     const problems=[]
     for(const i of [0,1,3,15,24,37,48,56,77,94,99]){
       display(items[i],0,false)
       if(document.documentElement.scrollWidth>innerWidth+1)problems.push(items[i].line)
     }
     return problems
   })
   assert.deepEqual(issues,[],width+"px ADR details")
 }
 await page.goto(adrURL.href+"#L129")
 await page.waitForFunction(()=>document.getElementById("key")?.textContent.includes("L129"))
 await page.locator("#shot").evaluate(img=>img.decode())
 assert.match(await page.textContent("#note"),/51\.2%/)
 await checkViewportColors(page,url)
 const layoutURL=new URL("layout.html",url)
 await page.goto(layoutURL.href)
 assert.equal(await page.locator('#frame option').count(),report.stats.layout.frames)
 const misplaced=await page.evaluate(entries=>{
   const problems=[]
   for(const c of entries){
     restore("#frames/"+c.frame+"/"+encodeURIComponent(c.control))
     if(document.getElementById("file").textContent!=="frames/"+c.frame||
        document.getElementById("picked").textContent!==c.control||
        document.querySelectorAll("#areas .selected").length!==1)problems.push(c)
   }
   return problems
 },mapped.links)
 assert.deepEqual(misplaced,[])
 const end=mapped.links.at(-1)
 await page.waitForFunction(hash=>location.hash===hash,"#frames/"+end.frame+"/"+encodeURIComponent(end.control))
 await page.reload()
 assert.equal(await page.textContent("#picked"),end.control)
 assert.equal(await page.textContent("#file"),"frames/"+end.frame)
 console.log("ADR checks",mapped.count,"frames",mapped.frames,"linked controls",mapped.links.length)
 const links=await page.evaluate(()=>model.frames.flatMap(row=>[
   new URL(row.file,location.href).href,new URL(row.route,location.href).href
 ]))
 assert.ok(links.every(href=>href.startsWith("file:")&&existsSync(fileURLToPath(href))))
 for(const [i,id] of ["lbl_receipt_1","lbl_cnc_tool","hub_project_search","trade_next","study_query","btn_mv_1"].entries()){
   await page.locator(".quick button").nth(i).click()
   await page.locator("#picture").evaluate(p=>p.decode())
   assert.equal(await page.textContent("#picked"),id)
   assert.equal(await page.locator("#areas .selected").count(),1)
   const offset=await page.evaluate(()=>{
     const [x,y,w,h]=visible[selected].bounds,[width,height]=current.size
     const rect=document.getElementById('picture').getBoundingClientRect()
     const mark=document.querySelector('#areas .selected').getBoundingClientRect()
     return Math.max(Math.abs(mark.x-rect.x-x*rect.width/width),Math.abs(mark.y-rect.y-y*rect.height/height),
       Math.abs(mark.width-w*rect.width/width),Math.abs(mark.height-h*rect.height/height))
   })
   assert(offset<1,"Misplaced inspected widget "+id)
 }
 await page.fill('#q',"study_query")
 assert((await page.locator('#frame option').count())>=30)
 await page.fill('#q',"missing-control-no-results")
 assert(await page.locator('#empty').isVisible())
 await page.click('#reset')
 for(const [group,n] of Object.entries(report.stats.layout.by_group)){
   await page.selectOption('#group',group)
   assert.equal(await page.locator('#frame option').count(),n)
   await page.locator("#picture").evaluate(p=>p.decode())
 }
 await page.goto(layoutURL.href+'#frames/84-cnc-check.png/lbl_cnc_tool')
 await page.waitForFunction(()=>document.querySelector('#picked')?.textContent==='lbl_cnc_tool')
 await page.reload()
 assert.equal(await page.textContent('#picked'),'lbl_cnc_tool')
 for(const width of [320,390,768,1024,1440]){
   await page.setViewportSize({width,height:840})
   assert(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1))
 }
 await page.goto(url+'#run-robot/5')
 await page.reload()
 await page.locator('.scene img').evaluate(i=>i.decode())
 const routes=await page.evaluate(()=>Object.fromEntries(data.runs.flatMap(run=>
   Object.keys(run.frames).map((frame,i)=>["#"+run.id+"/"+(i+1),frame])
 )))
 for(const [key,frame] of Object.entries(mapped.map))assert.equal(routes[key],frame,key)
 for(const entry of report.gate_records)assert.equal(routes[entry.screen],entry.capture,entry.revision)
 await checkEngineering(page,url)
 await checkRepairs(page,url)
 await checkMcp(page,url)
 await checkDispatch(page,url)
 await checkDispatch(page,url,"dispatch-one")
 await checkTour(page,url,routes,report)
 assert.deepEqual(errors,[])
 }finally{await browser.close()}
})().catch(e=>{console.error(e);process.exitCode=1})
