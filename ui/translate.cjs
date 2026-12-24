'use strict';
// Preserve chat prefixes locally. Names, timestamps and channel tags can bias language detection.
const prefix = /^(?:(?:\[\d{1,2}:\d\d(?::\d\d)?\]|\d{1,2}:\d\d(?::\d\d)?)\s*)?(?:\[[^\]\n]{1,18}\]\s*){0,2}(?:<[^<>\n]{1,32}>\s*|@?[\p{L}\d_.#-]{1,32}\s*:\s+|(?<=\])\s+)/u;
async function translate({text,from,to,chat},request=fetch) {
  if (!text || [...text].length>1200 || ![from,to].every(v=>/^[a-zA-Z-]+$/.test(v))) throw Error('input');
  const lines=text.split(/\r?\n/);
  const tags=lines.map(s=>chat ? (s.match(prefix)?.[0]||'') : '');
  const bodies=lines.map((s,i)=>s.slice(tags[i].length));
  const content=bodies.filter(s=>s.trim());
  if (!content.length) return {text,lang:''};
  const q = new URLSearchParams({client:'gtx',sl:from,tl:to,dt:'t',q:content.join('\n')});
  const result = await request('https://translate.googleapis.com/translate_a/single?'+q,{
    redirect:'error',signal:AbortSignal.timeout(6000)
  });
  if(!result.ok)throw Error('HTTP '+result.status);
  const data = await result.json();
  const translated=data[0].map(row=>typeof row[0]==='string'?row[0]:'').join('').trim();
  if(!translated)throw Error('empty');
  const output=translated.split(/\r?\n/);
  // Never attach a translation to the wrong sender when a provider joins lines.
  let index=0;
  const formatted=output.length===content.length
    ? bodies.map((s,i)=>tags[i]+(s.trim()?output[index++].trim():s)).join('\n')
    : translated;
  return {text:formatted,lang:typeof data[2]==='string'?data[2]:''};
}
module.exports=translate;
if(!module.parent) {
  const input=JSON.parse(require('node:fs').readFileSync(0,'utf8'));
  translate(input).then(data=>process.stdout.write(JSON.stringify(data))).catch(e=>{
    process.stderr.write(/^HTTP \d+$/.test(e.message)?e.message:'Translation unavailable');process.exitCode=1;
  });
}
