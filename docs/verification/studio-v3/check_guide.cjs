// Check the guide, release details and linked engineering and replay pages.
// Use the browser context created by check_viewer.cjs for all navigation.
const {fileURLToPath}=require('node:url')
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
 const wrist=Object.keys(JSON.parse(readFileSync(new URL("results.json",audit),"utf8")).wrist.frames)
 for(const [label,frame] of [["Wrist section","621-wrist-cut.png"],["Finger preview","625-finger-ready.png"]]){
   const number=wrist.indexOf(frame)+1
   assert(number>0)
   assert.equal(await page.getByRole("link",{name:label,exact:true}).getAttribute("href"),"index.html#wrist/"+number)
 }
 const published=JSON.parse(readFileSync(new URL("release.json",audit),"utf8")).gate_records.find(r=>r.revision===mesh.revision)
 assert.equal(await page.getByRole("link",{name:"Robot gate G5",exact:true}).getAttribute("href"),
              "index.html#release/"+published.screen.slice("#run-".length)+"/G5")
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
   const title=(await page.textContent("#review-"+n+" summary")).trim().replace(/^\d+\s+/,"")
   assert((await page.textContent("#summaryLink")).endsWith(title))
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
 for(const width of [320,390,520,521,768,810,811,875,1080,1440]){
   await page.setViewportSize({width,height:840})
   for(const hash of ["release","review-9","tests/9","wrist","compact"]){
     await page.goto(tour+"#"+hash)
     await page.waitForFunction(key=>key==="release"?!document.querySelector("#release").hidden:
       key.startsWith("tests/")?!document.querySelector("#results").hidden&&document.querySelector("#finding").value==="9":
       key.startsWith("review-")?document.getElementById(key).open:document.querySelector("#list [aria-current=step]").hash==="#"+key,hash)
     assert(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1),hash+" at "+width)
     assert(await page.evaluate(()=>[...document.querySelectorAll("select")].every(s=>!s.offsetHeight||s.offsetHeight>=40)),
       "Small menu target at "+hash+" "+width)
     if(hash==="tests/9"){
       // A native select can fit its cell and still make the page scroll
       // horizontally when WebKit lays out the selected option's text.
       const overflows=await page.evaluate(()=>{
         const bad=[]
         for(const select of document.querySelectorAll("#filters select")){
           const saved=select.selectedIndex
           for(const option of select.options){
             select.selectedIndex=option.index
             const label=select.parentElement
             if(label.scrollWidth>label.clientWidth+1||document.documentElement.scrollWidth>innerWidth+1)
               bad.push([select.id,option.text])
           }
           select.selectedIndex=saved
         }
         return bad
       })
       assert.deepEqual(overflows,[],"Test filter overflow at "+width)
     }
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
 assert.equal(await page.locator("#tools a").count(),13)
 assert.equal(report.exchanges.length,192)
 assert.equal(report.exchanges.filter(row=>row.rejected).length,24)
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

module.exports={checkEngineering,checkDispatch,checkRepairs,checkMcp,checkTour,checkProcesses,checkChineseTour,checkAssemblies,checkQuoteImage,checkPriceMath}

async function checkPriceMath(page,qty,row) {
  const cost=n=>"¥"+n.toLocaleString("zh-CN",{minimumFractionDigits:2,maximumFractionDigits:2})
  const label={fdm:"PETG-CF",sla:"光敏树脂",sls_mjf:"PA12-GF",cnc:"6061-T6",mold:"PC/ABS"}[row.process]
  const region=page.locator("#estimate")
  if (!await region.evaluate(e=>e.open))await region.locator("summary").click()
  assert.ok(await page.isVisible("#unitMath"))
  assert.ok((await page.textContent("#grade")).includes(label))
  const unit=await page.textContent("#unitMath")
  const total=await page.textContent("#lotMath")
  assert.ok(unit.endsWith(cost(row.unit_cost_cny)+"/件"))
  assert.equal(total,cost(row.unit_cost_cny)+" × "+qty.toLocaleString("zh-CN")+" 件 = "+cost(row.batch_cost_cny))
  const note=await page.textContent("#rateInputs")
  assert.ok(note.length>28 && note.includes("¥"))
  if(row.process==="mold"){
    assert.ok(note.includes("本批需 "+Math.ceil(qty/3000)+" 套"))
    assert.ok(unit.includes(cost(row.tooling_included_cny)+" ÷ "+qty.toLocaleString("zh-CN")))
  } else assert.ok(unit.includes({20:"100%",200:"94%",2000:"84%",5000:"74%"}[qty]))
  assert.match(await page.textContent("#rounding"),/单价四舍五入到分/)
}

async function checkQuoteImage(page,button,title,m){
  await page.click(button)
  assert((await page.textContent("#zoomLabel")).includes(title+" · "+m.study.part_id+" · "))
  const dims=await page.locator("#large").evaluate(async i=>{
    await i.decode()
    return [i.naturalWidth,i.naturalHeight,i.getAttribute("src").startsWith("data:") ? "" : i.getAttribute("src")]
  })
  assert.deepEqual(dims.slice(0,2),[1440,900])
  if(dims[2])assert.equal(dims[2],m.desktop.src)
  else assert(await page.evaluate(src=>document.getElementById("large").src===
    JSON.parse(document.getElementById("data").textContent).portable.images[src], m.desktop.src))
  await page.click("#close")
  assert(!await page.isVisible("#zoom"))
}

async function checkProcesses(page,url,routes) {
 const audit=new URL("processes.html",url).href
 const exchanges=JSON.parse(readFileSync(new URL("mcp.json",url),"utf8")).exchanges
 const requests=exchanges.filter(call=>call.tool==="node_explore_options")
 const currency=new Intl.NumberFormat("zh-CN",{minimumFractionDigits:2,maximumFractionDigits:2})
 const cost=n=>"¥"+currency.format(n)
 const ref=async(name,sample)=>{
   const href=await page.getAttribute(name,"href")
   assert.match(href,/^mcp\.html#node_explore_options\/[0-9]+$/)
   const entry=requests[Number(href.split("/").pop())-1]
   assert.equal(entry.id,sample.rpc)
   assert.deepEqual(entry.result.study,sample.study)
 }
 const screenshot=async(id,step,link,item)=>{
   const image=await page.locator(id).evaluate(async i=>{
     await i.decode()
     return [i.getAttribute("src"),i.naturalWidth,i.naturalHeight]
   })
   assert.deepEqual(image,[item.src,1440,900])
   assert.equal(await page.getAttribute(link,"href"),item.src)
   assert.equal(await page.getAttribute(step,"href"),item.run)
   assert.equal(routes[new URL(item.run,audit).hash],item.src.slice("frames/".length))
 }
 await page.setViewportSize({width:1440,height:960})
 await page.goto(audit)
 const {designs,gallery,priceShots,cases,meshes,walk,assemblies}=JSON.parse(await page.textContent("#data"))
 const keys=["fdm","mold","cnc","sla","sls_mjf"]
 assert.equal(await page.locator("#routes button").count(),5)
 assert.equal(await page.locator("#batches button").count(),4)
 assert.equal(await page.getAttribute("#routes [aria-pressed=true]","value"),"fdm")
 assert.equal(await page.getAttribute("#batches [aria-pressed=true]","value"),"200")
 assert.equal(await page.getAttribute("#displayMode [aria-pressed=true]","value"),"quote")
 for(const sample of designs[0].trials){
   const qty=sample.study.batch_qty
   await page.click('#displayMode [value="quote"]')
   await page.click('#batches [value="'+qty+'"]')
   await screenshot("#hero","#openTrial","#openImage",priceShots[qty])
   assert.ok((await page.innerText("#caption")).includes(qty.toLocaleString("zh-CN")+" 件"))
   assert.match(await page.innerText("#steps"),/工艺报价/)
   const href=await page.getAttribute("#getQuote","href")
   assert.match(href,/^data:text\/csv;charset=utf-8,%EF%BB%BF/)
   assert.equal(await page.getAttribute("#getQuote","download"),"coupling-"+qty+"-CNY.csv")
   const rows=decodeURIComponent(href.split(",")[1]).trim().split("\r\n")
   assert.equal(rows.length,6)
   for (const [i,key] of keys.entries()) {
     const q=sample.study.processes.find(r=>r.process===key)
     assert.deepEqual(rows[i+1].split(","),["coupling",String(qty),["FDM","注塑","CNC","SLA","SLS/MJF"][i],
       ...[q.unit_cost_cny,q.batch_cost_cny,q.tooling_included_cny,q.difference_per_piece_cny].map(v=>v.toFixed(2)),
       "几何估算，待复核"])
   }
   assert.equal(await page.locator("#itemized tr").count(),5)
   for(const [i,key] of keys.entries()){
     const row=sample.study.processes.find(r=>r.process===key)
     const line=page.locator("#itemized tr").nth(i)
     await line.locator("button").click()
     await checkPriceMath(page,qty,row)
     assert.equal(await line.getAttribute("aria-current"),"true")
     assert.equal(await page.innerText("#batchTotal"),cost(row.batch_cost_cny))
     const delta=row.difference_per_piece_cny
     assert.deepEqual(await line.locator("td").allTextContents(),[cost(row.unit_cost_cny),cost(row.batch_cost_cny),
       key==="mold"?cost(row.tooling_included_cny):"—",delta===0?"比较基准":(delta>0?"+":"−")+cost(Math.abs(delta))])
   }
   await page.click('#displayMode [value="preview"]')
   const find=key=>sample.study.processes.find(r=>r.process===key)
   assert.deepEqual(await page.locator(".route span").allTextContents(),keys.map(key=>cost(find(key).unit_cost_cny)))
   for(const key of keys){
     const row=find(key)
     await page.click('.route[value="'+key+'"]')
     assert.equal(await page.getAttribute("#routes [aria-pressed=true]","value"),key)
     await screenshot("#hero","#openTrial","#openImage",gallery[key])
     assert.equal(await page.innerText("#batchTotal"),cost(row.batch_cost_cny))
     assert.equal(await page.innerText("#guide"),row.next_check)
     assert.equal(await page.isVisible("#setup"),key==="mold")
     if(key==="mold")assert.ok((await page.innerText("#setup")).endsWith(cost(row.tooling_included_cny)))
     assert.equal(await page.innerText("#trend [aria-current] .end"),cost(row.unit_cost_cny))
     assert.match(await page.innerText("#caption"),/200 件/)
     assert.equal((await page.innerText("#caption")).includes("试算为"),qty!==200)
     await ref("#rpc",sample)
     assert.equal(new URL(page.url()).hash,"#"+key+"/"+qty)
   }
 }
 await page.reload()
 assert.equal(await page.getAttribute("#routes [aria-pressed=true]","value"),"sls_mjf")
 assert.equal(await page.getAttribute("#batches [aria-pressed=true]","value"),"5000")
 await page.focus('.route[value="sls_mjf"]')
 await page.keyboard.press("ArrowRight")
 assert.equal(await page.getAttribute("#routes [aria-pressed=true]","value"),"fdm")
 await page.click(".board .image")
 assert(await page.isVisible("#zoom"))
 assert.equal(await page.getAttribute("#large","src"),new URL(gallery.fdm.src,audit).href)
 await page.click("#actual")
 assert.equal(await page.getAttribute("#actual","aria-pressed"),"true")
 assert.equal(await page.locator("#large").evaluate(i=>i.clientWidth),1440)
 await page.keyboard.press("Escape")
 assert(!await page.isVisible("#zoom"))
 for(const key of ["size","group","purchase","repair"]){
   await page.click('#conditions [value="'+key+'"]')
   assert.equal(await page.getAttribute("#conditions [aria-pressed=true]","value"),key)
   await screenshot("#exception","#openCase","#caseImage",cases[key])
   assert((await page.innerText("#remedy")).length>18)
 }
 await page.reload()
 assert.equal(await page.getAttribute("#conditions [aria-pressed=true]","value"),"repair")
 assert.match(await page.innerText("#issue"),/9,991/)
 await page.click(".cases .image")
 assert.equal(await page.getAttribute("#large","src"),new URL(cases.repair.src,audit).href)
 await page.click("#close")
 const frame=(i,j,solo=0)=>page.waitForFunction(prefix=>document.querySelector("#shape").dataset.frame?.startsWith(prefix),[i,j,solo,""].join("/"))
 const colors=()=>page.locator("#shape").evaluate(c=>{
   const data=c.getContext("2d").getImageData(0,0,c.width,c.height).data
   let selected=0, other=0,x=0,y=0
   for(let i=0;i<data.length;i+=4){
     if(!data[i+3])continue
     if(data[i+1]>data[i+2]) selected++
     if(data[i+2]>data[i+1]){
       if(++other===1800){x=i/4%c.width; y=Math.floor(i/4/c.width)}
     }
   }
   return {selected,other,x:x/c.width*c.clientWidth,y:y/c.height*c.clientHeight}
 })
 assert.equal(designs.length,8)
 assert.equal(await page.locator("#design option").count(),8)
 let count=0
 for(const [i,model] of designs.entries()){
   await page.selectOption("#design",String(i))
   const samples=model.trials.filter(s=>s.study.batch_qty===200)
   assert.equal(await page.getAttribute("#samples","href"),"process-samples.zip")
   assert((await page.innerText("#samplePath")).includes(model.file))
   assert.equal(await page.locator("#member option").count(),samples.length)
   for(const [j,sample] of samples.entries()){
     if(samples.length>1)await page.selectOption("#member",String(j))
     await frame(i,j)
     const {study,center_mm,size_mm,mesh_sha256}=sample
     await checkQuoteImage(page,"#seeSample",model.file,sample)
     const triangles=Buffer.from(meshes[mesh_sha256],"base64")
     assert.equal(require('node:crypto').createHash("sha256").update(triangles).digest("hex"),mesh_sha256)
     assert((await page.innerText("#picked")).includes(study.part_id+" · "+triangles.length/36))
     assert((await page.innerText("#center")).includes(center_mm.join(", ")))
     assert.equal(await page.innerText("#measure"),size_mm.join(" × ")+" mm")
     assert.equal(await page.locator("#prices tr").count(),5)
     assert.equal(await page.locator("#prices .warn").count(),study.processes.filter(row=>row.geometry_block).length)
     assert.deepEqual(await page.locator("#prices .price").allTextContents(),
       keys.map(key=>cost(study.processes.find(row=>row.process===key).unit_cost_cny)))
     assert.equal((await page.innerText("#basisTitle")).includes("方坯"),i===5)
     await ref("#receipt",sample)
     assert.equal(await page.isDisabled("#isolate"),samples.length===1)
     if(samples.length>1){
       await page.click("#isolate")
       await frame(i,j,1)
       assert.equal((await colors()).other,0)
     }
     assert((await colors()).selected>700)
     if(samples.length>1)await page.click("#reset")
     count++
   }
 }
 assert.equal(count,15)
 await page.selectOption("#design","1")
 await frame(1,0)
 const at=await colors()
 assert(at.other>3000 && at.selected>3000)
 await page.locator("#shape").click({position:{x:at.x,y:at.y}})
 await frame(1,1)
 assert.equal(await page.inputValue("#member"),"1")
 await page.reload()
 await frame(1,1)
 assert.match(await page.innerText("#center"),/96, 22, 5\.5/)
 const initial=await page.getAttribute("#shape","data-frame")
 await page.focus("#shape")
 await page.keyboard.press("ArrowLeft")
 await page.waitForFunction(old=>document.querySelector("#shape").dataset.frame!==old,initial)
 await page.keyboard.press("Home")
 await page.waitForFunction(old=>document.querySelector("#shape").dataset.frame===old,initial)
 const rect=await page.locator("#shape").boundingBox()
 await page.mouse.move(rect.x+94,rect.y+133)
 await page.mouse.down()
 await page.mouse.move(rect.x+178,rect.y+164,{steps:4})
 await page.mouse.up()
 await page.waitForFunction(old=>document.querySelector("#shape").dataset.frame!==old,initial)
 await page.goto(audit+"#quote/20/mold")
 await page.waitForFunction(()=>document.querySelector("#hero").getAttribute("src").endsWith("653-quote-20.png"))
 assert.equal(await page.getAttribute("#routes [aria-pressed=true]","value"),"mold")
 await checkAssemblies(page,audit,assemblies,ref)
 await checkChineseTour(page,audit,routes,walk,false)
 for(const width of [320,375,390,760,820,1000,1080,1200,1360,1440]){
   await page.setViewportSize({width,height:844})
   await page.evaluate(()=>{
     document.querySelector('#batches [value="20"]').click()
     document.querySelector('.route[value="mold"]').click()
     document.getElementById("estimate").open=true
   })
   const issues=await page.evaluate(()=>{
     const bad=[]
     if(document.body.scrollWidth>innerWidth+1)bad.push("body")
     for(const el of document.querySelectorAll("button:not(:disabled),#estimate,#estimate p,#estimate summary,#estimate .sum span,.price,#batchTotal,#modelMeta,.controls label,.route span,.route b,.trendrow,.solid figcaption")){
       if(el.getClientRects().length && el.scrollWidth>el.clientWidth+1 && el.clientWidth>0)bad.push(el.outerHTML.slice(0,120))
     }
     document.querySelector('#displayMode [value="quote"]').click()
     for (const el of document.querySelectorAll("#offer,#offer td,#offer tr,#offer th")){
       if(el.getClientRects().length && el.scrollWidth>el.clientWidth+1 && el.clientWidth>0)bad.push(el.outerHTML.slice(0,120))
     }
     return bad
   })
   assert.deepEqual(issues,[],String(width))
 }
 for(const href of await page.locator("a[href]:not(#getQuote)").evaluateAll(a=>a.map(el=>el.href))) {
   assert(href.startsWith("file:")&&existsSync(fileURLToPath(href)),href)
 }
}

async function checkAssemblies(page,audit,assemblies,ref){
 await page.setViewportSize({width:1440,height:960})
 const currency=new Intl.NumberFormat("zh-CN",{minimumFractionDigits:2,maximumFractionDigits:2})
 const cost=n=>n===null?"待估":"¥"+currency.format(n)
 const totals={member:0,solid_stock:0,unavailable:0}
 let purchased=0
 for(const group of assemblies){
   await page.click('#assemblies button[value="'+group.scene+'"]')
   assert.equal(await page.locator("#componentList button").count(),group.members.length)
   assert.equal(await page.getAttribute("#seeAssembly","href"),"#tour/"+group.scene)
   for(const m of group.members){
     const s=m.study, key=s.part_id
     await page.click('#componentList button[value="'+key+'"]')
     assert.equal(await page.innerText("#componentName"),key)
     assert.equal(await page.inputValue("#component"),key)
     assert.equal(new URL(page.url()).hash,"#part/"+group.scene+"/"+key)
     assert.ok((await page.textContent("#componentSize")).includes(group.file))
     const data=await page.locator("#memberPrices tr").evaluateAll(list=>list.map(tr=>[...tr.children].map(c=>c.textContent)))
     assert.equal(data.length,5)
     for (const [i,kind] of ["fdm","mold","cnc","sla","sls_mjf"].entries()) {
       const row=s.processes.find(q=>q.process===kind)
       const d=row.difference_per_piece_cny
       assert.deepEqual(data[i],[["FDM","注塑","CNC","SLA","SLS/MJF"][i],cost(row.unit_cost_cny),
                      cost(row.batch_cost_cny),d==null?"—":d===0?"持平":(d>0?"+":"−")+cost(Math.abs(d)),row.next_check])
       totals[s.budget_basis]++
       if (kind==="mold" && s.budget_basis!=="unavailable")
         assert((await page.innerText("#memberTool")).endsWith(cost(row.tooling_included_cny)))
     }
     const note=await page.innerText("#componentNote")
     if(s.budget_basis==="unavailable"){
       assert.match(note,/没有厚度/)
       assert(!(await page.innerText("#memberPrices")).includes("¥"))
     }else if(s.budget_basis==="solid_stock"){
       assert.match(note,/实心方坯/)
       assert.match(await page.textContent("#amountLabel"),/方坯/)
     }else if(s.assigned==="standard_hardware"){
       purchased++
       assert.match(note,/保留原采购/)
     }
     assert.equal(await page.isVisible("#confirmed"),Boolean(m.reopened))
     if(m.reopened){
       assert.equal(group.scene,"mixed")
       const values={part_001:[3.99,3.14],part_004:[12.48,9.83]}[key]
       assert.deepEqual(m.reopened.quotes.map(q=>q.unit),values)
       assert.equal(await page.locator("#afterQuotes button").count(),2)
       assert.ok((await page.innerText("#confirmedName")).includes(cost(values[0])))
       for (const q of m.reopened.quotes){
         await page.click('#afterQuotes [value="'+q.qty+'"]')
         assert.ok((await page.textContent("#zoomLabel")).includes(cost(q.unit)))
         assert.equal(await page.locator("#large").evaluate(async i=>{await i.decode();return i.naturalWidth}),1440)
         const src=await page.getAttribute("#large","src")
         if(!src.startsWith("data:"))assert.equal(src,q.src)
         await page.click("#close")
       }
     }
     await ref("#memberRecord",m)
     await checkQuoteImage(page,"#seeQuote",group.title,m)
   }
 }
 assert.deepEqual(totals,{member:85,solid_stock:115,unavailable:5})
 assert(purchased>0)
 await page.goto(audit+"#part/robot/left_finger_a")
 await page.waitForFunction(()=>document.getElementById("componentName").textContent==="left_finger_a")
 await page.selectOption("#partFilter","需修复")
 assert.equal(await page.locator("#componentList button").count(),23)
 await page.selectOption("#partFilter","缺厚度")
 assert.equal(await page.textContent("#componentName"),"screen_surface")
 await page.setViewportSize({width:375,height:810})
 await page.selectOption("#partFilter","全部零件")
 await page.selectOption("#component","left_wrist_roll")
 assert.equal(await page.textContent("#componentName"),"left_wrist_roll")
 assert.match(await page.textContent("#componentNote"),/7,543/)
 assert(!await page.isVisible("#componentList"))
 await page.click("#seeAssembly")
 await page.waitForFunction(()=>document.getElementById("scene").value==="robot")
}

async function checkChineseTour(page,audit,routes,walk,portable){
 assert.equal(walk.length,55)
 const topics=Array.from(new Set(walk.map(item=>item.topic)))
 assert.equal(topics.length,5)
 await page.setViewportSize({width:1440,height:975})
 await page.goto(audit+"#tour/hub")
 const active=async row=>{
   assert.deepEqual(await page.evaluate(async()=>{
     const id=n=>document.getElementById(n), img=id("shot")
     await img.decode()
     const src=img.getAttribute("src")
     return [id("scene").value,id("subject").textContent,id("action").textContent,id("observation").textContent,
       img.naturalWidth,img.naturalHeight,src.startsWith("data:image/png;base64,")?id("rawScene").download:src,
       id("rawScene").href===img.src]
   }),[row.key,row.title,row.action,row.result,...row.size,portable?row.src.slice(7):row.src,true])
 }
 await active(walk[0])
 for(const row of walk){
   await page.locator('#scenes button[value="'+row.key+'"]').click()
   await active(row)
   const fragment="#run-"+row.key+"/"+row.position
   assert.equal(routes[fragment],row.src.slice(7))
   if(!portable){
     assert.equal(await page.getAttribute("#runScene","href"),"walkthrough.html"+fragment)
     assert.equal(await page.getAttribute("#layoutScene","href"),"layout.html#"+row.src)
   }
 }
 await page.click("#next")
 await active(walk[0])
 await page.click("#previous")
 await active(walk.at(-1))
 await page.focus("#scenes [aria-pressed=true]")
 await page.keyboard.press("Home")
 await page.keyboard.press("ArrowDown")
 await active(walk[1])
 for(const topic of topics){
   await page.selectOption("#topic",topic)
   const expected=walk.filter(t=>t.topic===topic)
   assert.equal(await page.locator("#scenes button").count(),expected.length)
   await active(expected[0])
 }
 await page.fill("#find","no_matching_feature")
 assert(await page.isVisible("#noMatch"))
 assert(!await page.isVisible("#tourResults"))
 assert(await page.isDisabled("#next"))
 await page.click("#clearSearch")
 await page.fill("#find","adora nano")
 assert.equal(await page.locator("#scenes button[value=robot]").count(),1)
 await page.click("#scenes button[value=robot]")
 await active(walk.find(t=>t.key==="robot"))
 await page.click("#shot")
 await page.click("#actual")
 assert.equal(await page.getAttribute("#actual","aria-pressed"),"true")
 await page.click("#close")
 await page.goto(audit+"#tour/mixed")
 await active(walk.find(t=>t.key==="mixed"))
 assert.equal(await page.inputValue("#find"),"")
 await page.setViewportSize({width:375,height:810})
 await page.selectOption("#scene","wrist")
 await active(walk.find(t=>t.key==="wrist"))
 assert(!await page.isVisible("#scenes"))
 await page.goto(audit+"#tour/compare")
 await active(walk.find(t=>t.key==="compare"))
}
