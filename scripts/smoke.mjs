import {createInterface} from 'node:readline';
import http from 'node:http';
import {pathToFileURL} from 'node:url';
import fs from 'node:fs';
import assert from 'node:assert/strict';
import {spawn,spawnSync} from 'node:child_process';
import {resolve,join} from 'node:path';
const dataDir=resolve(globalThis.process.env.AIBRO_TEST_DATA_DIR||'.aibro');
const executable=resolve(globalThis.process.env.AIBRO_TEST_AGENT||'target/bundle/aibro-agent.exe');
const connection=JSON.parse(fs.readFileSync(join(dataDir,'connection.json'),'utf8'));
const headers={'Authorization':`Bearer ${connection.token}`,'Content-Type':'application/json'};
let checks=0;
async function call(command,ok=true){
  const r=await fetch(connection.url+'/command',{method:'POST',headers,body:JSON.stringify(command)});
  const v=await r.json();assert.equal(v.ok,ok,JSON.stringify(v));checks++;return ok?v.data:v.error;
}
const fixture=http.createServer((req,res)=>{
  res.setHeader('Content-Type','text/html; charset=utf-8');
  if(req.url==='/next'){res.end('<title>Next</title><h1>Destination reached</h1>');return;}
  res.end(`<!doctype html><title>Aibro fixture</title><style>body{font:18px sans-serif;padding:24px}a{display:inline-block}button,input,select{margin:8px;padding:8px}#covered{position:relative}#cover{position:absolute;inset:0;background:#888;z-index:2}</style>
  <h1>Agent test page</h1><label>Name <input id=name></label><label>Secret <input type=password value=never-log-me></label>
  <iframe title="Editor" srcdoc="<label>Frame text<input value='old'></label>"></iframe>
  <label>Date <input type=date onchange="result.textContent=this.value"></label>
  <label>Month <input type=month onchange="result.textContent=this.value"></label>
  <button id=save onclick="document.querySelector('#result').textContent=document.querySelector('#name').value+':'+event.isTrusted">Save</button>
  <input type=file onchange="document.querySelector('#result').textContent='attached '+this.files[0].name"><button onclick="navigator.geolocation.getCurrentPosition(()=>{},()=>{})">Request location</button><output id=result></output><button disabled>Disabled</button>
  <span id=covered><button>Covered</button><span id=cover></span></span>
  <label>Color<select id=color onchange="document.querySelector('#result').textContent=this.value"><option value=red>Red</option><option value=blue>Blue</option></select></label>
  <a href=/next>Next page</a><a href=/next target=_blank>New tab</a><button onclick="window.open('/next','_blank','popup')">Popup window</button><div id=shadow></div><script>document.querySelector('#shadow').attachShadow({mode:'open'}).innerHTML='<button>Shadow action</button>'</script>`);
});
await new Promise(resolve=>fixture.listen(0,'127.0.0.1',resolve));
let tab;
try{
  const unauthorized=await fetch(connection.url+'/command',{method:'POST',body:'{"op":"tabs"}'});assert.equal(unauthorized.status,401);checks++;
  const origin=await fetch(connection.url+'/command',{method:'POST',headers:{...headers,Origin:'https://evil.example'},body:'{"op":"tabs"}'});assert.equal(origin.status,401);checks++;
  const local=fs.mkdtempSync(join(dataDir,'local-preview-'));
  const html=join(local,'한글 #1.html');
  const image=join(local,'sample.png');
  try {
    fs.writeFileSync(image,Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=','base64'));
    fs.writeFileSync(html,'<title>Local preview</title><img src="sample.png" alt="Sample">');
    const preview=await call({op:'open',url:html});
    tab=preview.tab;
    assert.equal(preview.page.title,'Local preview');
    assert.equal(await call({op:'eval',tab,script:'document.images[0].naturalWidth'}),1);
    await call({op:'navigate',tab,url:pathToFileURL(image).href});
    assert.equal(await call({op:'eval',tab,script:'document.images[0].naturalWidth'}),1);
    await call({op:'navigate',tab,url:resolve('Cargo.toml')},false);
    await call({op:'close',tab});
    tab=undefined;
  } finally {
    for(const file of [html,image]) if(fs.existsSync(file)) fs.unlinkSync(file);
    fs.rmdirSync(local);
  }
  const opened=await call({op:'open',url:`http://127.0.0.1:${fixture.address().port}/`});tab=opened.tab;
  let page=opened.page;
  const target=name=>{const el=page.elements.find(e=>e.name===name);assert.ok(el,`Missing ${name}`);return el.ref;};
  assert.equal(page.title,'Aibro fixture');assert.ok(page.elements.some(e=>e.name==='Shadow action'));assert.ok(!JSON.stringify(page).includes('never-log-me'));checks++;
  page=await call({op:'snapshot',tab,omit_text:true,interactive_only:true,options_limit:0});
  assert.equal(page.text,undefined);
  assert.deepEqual(page.elements.find(e=>e.role==='combobox').options,[]);
  page=await call({op:'fill',tab,target:target('Frame text'),replace:true,text:'frame'});
  assert.equal(page.elements.find(e=>e.name==='Frame text').value,'frame');
  page=await call({op:'click',tab,target:target('Frame text')});
  page=await call({op:'press',tab,key:'a',modifiers:['Control']});
  page=await call({op:'type',tab,text:'한글'});
  assert.equal(page.elements.find(e=>e.name==='Frame text').value,'한글');
  const stale=target('Save');page=await call({op:'fill',tab,target:target('Name'),text:'안녕 AI browser'});
  const recovered=await call({op:'click',tab,target:stale,refresh_on_stale:true});
  assert.equal(recovered.clicked,false);
  page=recovered.page;
  page=await call({op:'fill',tab,target:target('Name'),text:'안녕 AI browser',verify:true,retry:true});
  const point=await call({op:'eval',tab,script:"const b=document.getElementById('save'); b.scrollIntoView(); const r=b.getBoundingClientRect(); ({x:Math.floor(r.left+r.width/2),y:Math.floor(r.top+r.height/2)})"});
  page=await call({op:'click',tab,...point});
  assert.ok(page.text.includes('안녕 AI browser:true'));
  assert.equal(page.elements.find(e=>e.name==='Name').value,'안녕 AI browser');checks++;
  assert.match(await call({op:'click',tab,target:stale},false),/Stale reference/);
  for(const [name,text,invalid] of [['Date','2026-11-24','2026-02-30'],['Month','2026-11','2026-13']]){
    page=await call({op:'fill',tab,target:target(name),text});
    assert.equal(page.elements.find(e=>e.name===name).value,text);
    assert.ok(page.text.includes(text));
    assert.match(await call({op:'fill',tab,target:target(name),text:invalid},false),/Invalid value/);
    page=await call({op:'snapshot',tab});
    assert.equal(page.elements.find(e=>e.name===name).value,text);
  }
  page=await call({op:'click',tab,target:target('Save')});assert.ok(page.text.includes('안녕 AI browser:true'));checks++;
  assert.match(await call({op:'click',tab,target:target('Disabled')},false),/disabled/);
  assert.match(await call({op:'click',tab,target:target('Covered')},false),/covered/);
  page=await call({op:'select',tab,target:target('Color'),value:'blue'});assert.ok(page.text.includes('blue'));checks++;
  const png=await call({op:'screenshot',tab});assert.ok(Buffer.from(png.base64,'base64').subarray(0,8).equals(Buffer.from([137,80,78,71,13,10,26,10])));checks++;
  page=await call({op:'click',tab,target:target('Next page')});assert.equal(page.title,'Next');checks++;
  page=await call({op:'back',tab});assert.equal(page.title,'Aibro fixture');checks++;
  page=await call({op:'forward',tab});assert.equal(page.title,'Next');checks++;
  assert.match(await call({op:'forward',tab},false),/No forward history entry/);
  page=await call({op:'back',tab});assert.equal(page.title,'Aibro fixture');checks++;
  page=await call({op:'reload',tab});assert.equal(page.title,'Aibro fixture');checks++;
  await call({op:'scroll',tab,y:200});await call({op:'press',tab,key:'Tab'});
  await call({op:'navigate',tab,url:'javascript:alert(1)'},false);
  await call({op:'click',tab,target:'missing',extra:true},false);
  const process=spawn(executable,['--data-dir',dataDir],{stdio:['pipe','pipe','pipe']});
  let output='';let errors='';process.stdout.on('data',d=>output+=d);process.stderr.on('data',d=>errors+=d);
  for(const request of [
    {id:1,method:'initialize',params:{protocolVersion:'2025-11-25',capabilities:{},clientInfo:{name:'smoke',version:'1'}}},
    {method:'notifications/initialized'}, {id:2,method:'tools/list'},
    {id:3,method:'tools/call',params:{name:'browser',arguments:{op:'tabs'}}},
    {id:4,method:'tools/call',params:{name:'browser',arguments:{op:'screenshot',tab}}}
  ])process.stdin.write(JSON.stringify({jsonrpc:'2.0',...request})+'\n');
  process.stdin.end();const exit=await new Promise(resolve=>process.on('exit',resolve));assert.equal(exit,0,errors);
  const messages=output.trim().split('\n').map(l=>JSON.parse(l));assert.equal(messages.length,4);assert.equal(messages[0].result.protocolVersion,'2025-11-25');
  assert.equal(messages[1].result.tools[0].name,'browser');assert.equal(messages[2].result.isError,false);assert.equal(messages[3].result.content[0].type,'image');checks++;
  const attached = command => spawnSync(executable, ['--data-dir', dataDir, '--call', JSON.stringify(command)], {
    encoding: 'utf8', env: {...globalThis.process.env, AIBRO_TAB_ID: String(tab)}
  });
  const listed = attached({op:'tabs'});
  assert.equal(listed.status,0);
  assert.deepEqual(JSON.parse(listed.stdout).data.map(t=>t.tab),[tab]); checks++;
  const other = (await call({op:'tabs'})).find(t=>t.tab!==tab);
  assert.ok(other);
  for (const command of [{op:'snapshot',tab:other.tab},{op:'close',tab},{op:'shutdown'}]) {
    const denied=attached(command);
    assert.notEqual(denied.status,0);
    assert.match(denied.stderr,/controls tab/); checks++;
  }
  const shared=spawn(executable,['--data-dir',dataDir],{
    stdio:['pipe','pipe','inherit'],env:{...globalThis.process.env,AIBRO_FOLLOW_ACTIVE:'1'}
  });
  const lines=createInterface({input:shared.stdout})[Symbol.asyncIterator]();
  let sequence=0;
  async function rpc(method,params) {
    shared.stdin.write(JSON.stringify({jsonrpc:'2.0',id:++sequence,method,params})+'\n');
    const line=await lines.next();
    assert.equal(line.done,false);
    return JSON.parse(line.value).result;
  }
  async function sharedCall(args) {
    const response=await rpc('tools/call',{name:'browser',arguments:args});
    assert.equal(response.isError,false,response.content[0].text);
    return JSON.parse(response.content[0].text);
  }
  try {
    await rpc('initialize',{protocolVersion:'2025-11-25'});
    const tools=await rpc('tools/list',{});
    assert.ok(tools.tools[0].inputSchema.properties.op.enum.includes('open')); checks++;
    assert.ok(tools.tools[0].inputSchema.properties.op.enum.includes('close')); checks++;
    const visible=await sharedCall({op:'tabs'});
    assert.ok(visible.length>=2);
    await sharedCall({op:'switch',tab:other.tab});
    assert.equal((await sharedCall({op:'tabs'})).find(t=>t.active).tab,other.tab);
    await sharedCall({op:'switch',tab}); checks++;
    const independent=await sharedCall({op:'snapshot',tab});
    await call({op:'snapshot',tab});
    await sharedCall({op:'fill',tab,target:independent.elements.find(e=>e.name==='Name').ref,text:'independent'});checks++;
    let fixturePage=await sharedCall({op:'snapshot',tab});
    fixturePage=await sharedCall({op:'upload',tab,target:fixturePage.elements.find(e=>e.inputType==='file').ref,files:[resolve('Cargo.toml')]});
    assert.ok(fixturePage.text.includes('attached Cargo.toml'));checks++;
    await sharedCall({op:'permissions',tab});
    await sharedCall({op:'click',tab,target:fixturePage.elements.find(e=>e.name==='Request location').ref});
    let pending=[];
    for(let i=0;i<30 && !pending.length;i++){pending=await sharedCall({op:'permissions',tab});if(!pending.length)await new Promise(done=>setTimeout(done,100));}
    assert.ok(pending.some(p=>p.permissions.includes('geolocation')));
    await sharedCall({op:'permission',tab,request:pending[0].request,allow:false});checks++;
    const fresh=await sharedCall({op:'open',url:'about:blank'});
    try {
      assert.equal((await sharedCall({op:'tabs'})).find(t=>t.active).tab,fresh.tab); checks++;
      const page=await sharedCall({op:'navigate',tab:fresh.tab,url:`http://127.0.0.1:${fixture.address().port}/next`});
      assert.equal(page.title,'Next'); checks++;
      const denied=await rpc('tools/call',{name:'browser',arguments:{op:'close',tab}});
      assert.equal(denied.isError,true); checks++;
    } finally {await sharedCall({op:'close',tab:fresh.tab});}
    for(let attempt=0;attempt<40;attempt++){
      if((await call({op:'tabs'})).some(t=>t.active && t.tab===tab))break;
      await new Promise(done=>setTimeout(done,50));
    }
    for (const name of ['New tab','Popup window']) {
      const before=await sharedCall({op:'snapshot',tab});
      const link=before.elements.find(e=>e.name===name);
      assert.ok(link);
      await sharedCall({op:'click',tab,target:link.ref});
      let selected;
      for(let attempt=0;attempt<40;attempt++){
        selected=(await sharedCall({op:'tabs'})).find(t=>t.active);
        if(selected.tab!==tab)break;
        await new Promise(done=>setTimeout(done,50));
      }
      assert.notEqual(selected.tab,tab); checks++;
      const next=await sharedCall({op:'snapshot',tab:selected.tab});
      assert.equal(next.title,'Next'); checks++;
      await call({op:'close',tab:selected.tab});
      for(let attempt=0;attempt<40;attempt++){
        const current=await call({op:'tabs'});
        if(current.some(t=>t.active && t.tab===tab))break;
        await new Promise(done=>setTimeout(done,50));
      }
      assert.equal((await sharedCall({op:'tabs'})).find(t=>t.active).tab,tab); checks++;
    }
  } finally {shared.stdin.end();shared.kill();}
  await call({op:'close',tab});tab=undefined;
  console.log(`PASS: ${checks} checks (real CEF browser + HTTP + MCP)`);
}finally{
  if(tab)await call({op:'close',tab}).catch(()=>{});
  fixture.closeAllConnections();await new Promise(resolve=>fixture.close(resolve));
}
