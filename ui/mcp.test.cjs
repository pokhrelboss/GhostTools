const test=require('node:test'),assert=require('node:assert/strict');
const path=require('node:path');
function run(folder,...requests){
  const messages=[{method:'initialize',params:{protocolVersion:'2025-11-25'}},...requests];
  const result=require('node:child_process').spawnSync(process.execPath,[path.join(__dirname,'mcp.cjs'),...folder],{
    encoding:'utf8',input:messages.map((m,id)=>JSON.stringify({id,jsonrpc:'2.0',...m})).join('\n')+'\n'
  });
  assert.equal(result.status,0,result.stderr);
  const responses=result.stdout.trim().split('\n').map(s=>JSON.parse(s));
  assert.equal(responses[0].result.protocolVersion,'2025-11-25');
  return responses.slice(1);
}
const call=(name,args)=>({method:'tools/call',params:{name,arguments:args}});
test('No filesystem tools by default',()=>{
  const [list,color,search,blocked]=run([],{method:'tools/list'},call('ghosttools_color',{hex:'#60e5a0'}),call('ghosttools_search',{query:'OCR'}),call('ghosttools_files',{}));
  assert.equal(list.result.tools.length,2);
  assert.deepEqual(JSON.parse(color.result.content[0].text).rgb,[96,229,160]);
  assert.match(search.result.content[0].text,/Live OCR/);
  assert.equal(blocked.error.code,-32602);
});
test('Only files inside the chosen directory',()=>{
  const [file,bad,ads]=run([__dirname],...['en.json','../Cargo.toml','en.json:stream'].map(name=>call('ghosttools_inspect',{name})));
  assert.match(file.result.content[0].text,/sha256/);
  assert.ok(bad.result.isError&&ads.result.isError);
});
