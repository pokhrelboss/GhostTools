'use strict';
// GhostTools stdio server. No network listener and no arbitrary command execution.
const fs=require('node:fs'),path=require('node:path'),crypto=require('node:crypto');
const catalog=require('./en.json').filter(t=>!t.disabled);
const folder=process.argv[2] ? fs.realpathSync(process.argv[2]) : null;
const tools=[];
function tool(name,description,properties={},required=[]){
  tools.push({name,description,inputSchema:{type:'object',properties,required,additionalProperties:false},annotations:{readOnlyHint:true,openWorldHint:false}});
}
tool('ghosttools_search','Find GhostTools tools by name, category or keyword.',{query:{type:'string'}});
tool('ghosttools_color','Convert a hex color to RGB and recommend black or white text.',{hex:{type:'string'}},['hex']);
if(folder){
  tool('ghosttools_files','List up to 200 regular files in the configured folder.');
  tool('ghosttools_inspect','Get size, SHA-256 and modification time for one file up to 512 MiB.',{name:{type:'string'}},['name']);
}
function regular(name){
  if(!name||/[\\/:*?"<>|\x00-\x1f]|[. ]$/.test(name)||/^(con|prn|aux|nul|com\d|lpt\d)(\.|$)/i.test(name))return false;
  const file=path.join(folder,name);
  const st=fs.lstatSync(file);
  return st.isFile() && st.nlink===1 && path.dirname(fs.realpathSync(file))===folder;
}
function call(name,args){
  switch(name){
    case 'ghosttools_search': {
      const q=(args.query||'').trim().toLowerCase().split(/\s+/);
      return catalog.filter(t=>q.every(w=>[t.title,t.sub,t.tags,t.category].join(' ').toLowerCase().includes(w)))
        .map(({title,sub,category})=>({title,description:sub,category}));
    }
    case 'ghosttools_color': {
      if(!/^#?[a-f0-9]{6}$/i.test(args.hex))throw Error();
      const values=args.hex.replace('#','').match(/../g).map(s=>parseInt(s,16));
      const [r,g,b]=values.map(x=>x/255).map(v=>v<=0.04045?v/12.92:((v+0.055)/1.055)**2.4);
      return {rgb:values,text:0.2126*r+0.7152*g+0.0722*b>0.179?'black':'white'};
    }
    case 'ghosttools_files':return fs.readdirSync(folder).filter(n=>{try{return regular(n)}catch{return false}}).slice(0,200);
    case 'ghosttools_inspect': {
      if(!regular(args.name))throw Error();
      const fd=fs.openSync(path.join(folder,args.name),'r');
      try{
        const st=fs.fstatSync(fd);
        if(!st.isFile()||st.size>512*1024*1024)throw Error();
        const hash=crypto.createHash('sha256'),buf=Buffer.alloc(65536);
        for(let left=st.size;left>0;){
          const n=fs.readSync(fd,buf,0,Math.min(left,buf.length),null);
          if(!n)throw Error();
          hash.update(buf.subarray(0,n));left-=n;
        }
        return {size:st.size,modified:st.mtime,sha256:hash.digest('hex')};
      }finally{fs.closeSync(fd)}
    }
  }
}
const versions=['2025-11-25','2025-06-18','2025-03-26','2024-11-05'];
const send=data=>process.stdout.write(JSON.stringify({jsonrpc:'2.0',...data})+'\n');
let ready=false;
require('node:readline').createInterface({input:process.stdin,crlfDelay:Infinity}).on('line',line=>{
  let msg;
  try{msg=JSON.parse(line)}catch{return send({id:null,error:{code:-32700,message:'Parse error'}})}
  const {id,method,params={}}=msg||{};
  const fail=(code,message)=>send({id:id??null,error:{code,message}});
  if(msg?.jsonrpc!=='2.0'||typeof method!=='string')return fail(-32600,'Invalid request');
  if(id===undefined)return;
  const ok=result=>send({id,result});
  if(method==='ping')return ok({});
  if(method==='initialize'){
    ready=true;
    return ok({protocolVersion:versions.includes(params?.protocolVersion)?params.protocolVersion:versions[0],
      capabilities:{tools:{}},serverInfo:{name:'ghosttools',version:'1.9.0'}});
  }
  if(!ready)return fail(-32600,'Initialize first');
  if(method==='tools/list')return ok({tools});
  if(method!=='tools/call')return fail(-32601,'Method not found');
  const schema=tools.find(t=>t.name===params?.name)?.inputSchema,a=params?.arguments??{};
  if(!schema||typeof a!=='object'||Array.isArray(a)||schema.required.some(k=>!Object.hasOwn(a,k))||
    Object.keys(a).some(k=>!Object.hasOwn(schema.properties,k)||typeof a[k]!=='string'))return fail(-32602,'Invalid tool or arguments');
  try{ok({content:[{type:'text',text:JSON.stringify(call(params.name,a))}]})}
  catch{ok({isError:true,content:[{type:'text',text:'Invalid value or file unavailable in the allowed folder.'}]})}
});

