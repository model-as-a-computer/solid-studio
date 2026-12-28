// Check the exported single-file walkthrough against the checked report in this folder.
const name=process.env.PLAYWRIGHT_BROWSER||'chromium';
const engine=require(process.env.PLAYWRIGHT_MODULE||'playwright')[name];
const path=require('node:path'),{pathToFileURL}=require('node:url');
const {checkChineseTour,checkAssemblies,checkQuoteImage,checkPriceMath}=require("./check_guide.cjs");
const assert=require("node:assert/strict");
const {readFileSync}=require("node:fs");
assert(["chromium","webkit","firefox"].includes(name),"Unknown PLAYWRIGHT_BROWSER");
assert(process.argv.length===3,"Supply the exported HTML file");
const base=__dirname;
const target=process.argv[2];
const p=pathToFileURL(path.resolve(target)).href;
const unpacked=readFileSync(path.join(base,"processes.html"),'utf8');
const source=JSON.parse(unpacked.split('id="data">')[1].split('</script>')[0]);
const results=JSON.parse(readFileSync(path.join(base,"results.json"),"utf8"));
const routes={};
for(const [key,record] of Object.entries(results))
 Object.keys(record.frames).forEach((file,i)=>{routes["#run-"+key+"/"+(i+1)]=file});
const html=readFileSync(target,"utf8");
assert(!["/Users/","/private/var/folders/","/tmp/"].some(s=>html.includes(s)));
const data=JSON.parse(html.split('id="data">')[1].split('</script>')[0]);
const embedded=data.portable;delete data.portable;assert.deepStrictEqual(data,source);
const selected=[...Object.values(data.gallery),...Object.values(data.cases),...Object.values(data.priceShots),...data.walk];
for(const design of data.designs)for(const trial of design.trials)
 if(trial.study.batch_qty===200)selected.push(trial.desktop);
for(const group of data.assemblies)for(const member of group.members)
 selected.push(member.desktop,...(member.reopened?.quotes||[]));
assert.deepEqual(new Set(Object.keys(embedded.images)),new Set(selected.map(item=>item.src)));
for(const [name,uri] of Object.entries(embedded.images)) {
 assert(["frames/","quotations/"].some(prefix=>prefix+path.basename(name)===name)&&name.endsWith(".png"));
 assert(readFileSync(path.join(base,name)).equals(Buffer.from(uri.split(',')[1],"base64")),name)
}
const samples=readFileSync(path.join(base,'process-samples.zip'));
assert(samples.equals(Buffer.from(embedded.samples.split(',')[1],"base64")));
(async()=>{
 const options={headless:true};
 if(name==="chromium"){
   options.executablePath=process.env.CHROMIUM_EXECUTABLE;
   options.args=["--disable-background-networking","--disable-extensions","--disable-default-apps","--no-first-run"];
 }
 const browser=await engine.launch(options);
 try {
 const page=await browser.newPage({acceptDownloads:true});
 const errors=[],external=[];
 await page.route(/^https?:/,r=>{external.push(r.request().url());r.abort()});
 page.on("pageerror",e=>errors.push(e.toString()))
 page.on("console",e=>{if(e.type()==="error")errors.push(e.text().slice(0,240))})
 page.setDefaultTimeout(20000);
 await page.goto(p);
 const download=async id=>{
   const [down]=await Promise.all([page.waitForEvent("download"),page.click(id)]);
   assert(!await down.failure());
   return readFileSync(await down.path())
 }
 assert((await download("#samples")).equals(samples))
 assert((await download("#getPrices")).equals(readFileSync(path.join(base,'process-members.csv'))))
 assert((await download("#getQuote")).toString().includes('coupling,200,注塑,159.79,31958.00,30456.00,149.07'))
 await checkAssemblies(page,p,data.assemblies,async(selector,m)=>{
   const href=await page.getAttribute(selector,"href")
   assert.deepEqual(JSON.parse(decodeURIComponent(href.split(",")[1])),m.study)
 })
 for(const sample of data.designs[0].trials){
   await page.click('#batches button[value="'+sample.study.batch_qty+'"]')
   await page.click('#displayMode button[value="quote"]')
   assert.equal(await page.getAttribute("#openImage","download"),data.priceShots[sample.study.batch_qty].src.slice(7))
   assert.equal(await page.locator("#itemized tr").count(),5)
   await page.click('#displayMode button[value="preview"]')
   for(const [key,image] of Object.entries(data.gallery)){
     await page.click('#routes button[value="'+key+'"]')
     await checkPriceMath(page,sample.study.batch_qty,sample.study.processes.find(t=>t.process===key))
     assert.equal(await page.locator("#hero").evaluate(async i=>{await i.decode();return i.naturalWidth}),1440)
     assert.equal(await page.getAttribute("#openImage","download"),image.src.slice(7))
   }
 }
 assert.deepStrictEqual(JSON.parse(await download("#rpc")),data.designs[0].trials.at(-1).study)
 assert((await download("#openImage")).equals(readFileSync(path.join(base,data.gallery.sls_mjf.src))))
 await page.click("#openTrial")
 await page.waitForFunction(()=>document.getElementById("scene").value==="compare")
 assert.equal(await page.inputValue("#scene"),"compare")
 for (const [key,example] of Object.entries(data.cases)) {
   await page.click('#conditions button[value="'+key+'"]')
   assert.equal(await page.locator("#exception").evaluate(async i=>{await i.decode();return i.naturalWidth}),1440)
   await page.click("#openCase")
   await page.waitForFunction(key=>document.getElementById("scene").value===key,example.run.split("#run-")[1].split("/")[0])
   assert.equal(await page.inputValue("#scene"),example.run.split("#run-")[1].split("/")[0])
 }
 for(const [i,design] of data.designs.entries()){
   await page.selectOption("#design",String(i))
   const items=design.trials.filter(t=>t.study.batch_qty===200)
   for(const [j,item] of items.entries()){
     if(items.length>1)await page.selectOption("#member",String(j))
     await checkQuoteImage(page,"#seeSample",design.file,item)
   }
 }
 await page.selectOption("#design","1")
 await page.selectOption("#member","1")
 assert.deepStrictEqual(JSON.parse(await download("#receipt")),data.designs[1].trials[1].study)
 await checkChineseTour(page,p,routes,data.walk,true)
 const links=await page.locator("a").evaluateAll(a=>a.filter(el=>!el.download && !el.getAttribute('href')?.startsWith('#')).map(el=>el.outerHTML.slice(0,110)))
 assert.deepEqual(links,[])
 assert.deepEqual([...new Set(external)],[])
 assert.deepEqual(errors,[])
 console.log('Offline',name,'all',data.walk.length,'chapters and',Object.keys(embedded.images).length,'embedded frames, matched data and 6 downloads, zero external requests')
 } finally {await browser.close()}
})().catch(e=>{console.error((e.stack||e).toString().slice(0,1060));process.exitCode=1})
