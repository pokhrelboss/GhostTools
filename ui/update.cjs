'use strict';
// GhostTools's public feed carries only installers. Verify the signed tag and both
// digests before making either file available to the Windows bootstrapper.
const fs=require('node:fs'),path=require('node:path'),crypto=require('node:crypto');
const repo='pokhrelboss/GhostTools';
const key=crypto.createPublicKey({type:'spki',format:'der',key:Buffer.from('MCowBQYDK2VwAyEA2CFmmEuJ1OD0nt0DyW/NUWfC9azDU9KEtqnsEJVCsJs=','base64')});
const headers={'User-Agent':'GhostTools-Windows'};
async function latest(){
  const req=await fetch('https://api.github.com/repos/'+repo+'/releases/latest',{headers,signal:AbortSignal.timeout(15000)});
  if(!req.ok)throw Error('Release unavailable');
  const r=await req.json();
  if(r.draft||r.prerelease||!/^v\d+\.\d+\.\d+$/.test(r.tag_name))throw Error('Invalid release');
  const assets=['GhostTools-Setup.exe','GhostTools-Setup.msi'].map(name=>{
    const a=r.assets.find(x=>x.name===name&&x.state==='uploaded');
    if(!a||!/^sha256:[0-9a-f]{64}$/.test(a.digest)||a.size<=0||a.size>600*1024*1024)throw Error('Invalid asset');
    return a;
  });
  const signature=r.body.match(/GhostTools-Signature: ([A-Za-z0-9+/=]+)/)?.[1];
  const msg=[r.tag_name,...assets.map(a=>a.digest)].join('\n');
  if(!signature||!crypto.verify(null,Buffer.from(msg),key,Buffer.from(signature,'base64')))throw Error('Signature mismatch');
  return {tag:r.tag_name,assets};
}
async function download(tag,assets,folder){
  const total=assets.reduce((n,a)=>n+a.size,0);
  let progress=0,last=0;
  for(const a of assets){
    const res=await fetch('https://github.com/'+repo+'/releases/download/'+tag+'/'+a.name,
      {headers,signal:AbortSignal.timeout(900000)});
    if(!res.ok||!res.url.startsWith('https://'))throw Error('Unavailable');
    const hash=crypto.createHash('sha256');
    const part=path.join(folder,a.name+'.part');
    const file=fs.openSync(part,'wx');
    let bytes=0;
    try{
      for await(const chunk of res.body){
        bytes+=chunk.length;
        if(bytes>a.size)throw Error('Length mismatch');
        hash.update(chunk);
        if(fs.writeSync(file,chunk)!==chunk.length)throw Error('Short write');
        progress+=chunk.length;
        const percent=Math.floor(progress*100/total);
        if(percent>last){process.stdout.write(percent+'\n');last=percent;}
      }
    }finally{fs.closeSync(file)}
    if(bytes!==a.size||'sha256:'+hash.digest('hex')!==a.digest)throw Error('Hash mismatch');
  }
  for(const a of assets)fs.renameSync(path.join(folder,a.name+'.part'),path.join(folder,a.name));
}
latest().then(({tag,assets})=>{
  if(!process.argv[1])return process.stdout.write(tag);
  if(process.argv[1]!==tag)throw Error('Release changed');
  return download(tag,assets,process.argv[2]);
}).catch(()=>process.exitCode=1);

