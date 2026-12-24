'use strict';
// Writes the release text with the signature the updater checks.
// usage: SIGNING_KEY=<pem> node notes.cjs <tag> <GhostTools-Setup.exe>
const fs=require('node:fs'),path=require('node:path'),crypto=require('node:crypto');
const [tag,setup]=process.argv.slice(2),root=path.join(__dirname,'..');
const digest=crypto.createHash('sha256').update(fs.readFileSync(setup)).digest('hex');
const msg=Buffer.from([tag,'sha256:'+digest].join('\n'));
const signature=crypto.sign(null,msg,crypto.createPrivateKey(process.env.SIGNING_KEY));
// Installed copies only trust the key in the updater, so check against that one.
const known=fs.readFileSync(path.join(root,'ui/update.cjs'),'utf8').match(/Buffer\.from\('([^']+)','base64'\)/)[1];
if(!crypto.verify(null,msg,crypto.createPublicKey({type:'spki',format:'der',key:Buffer.from(known,'base64')}),signature))throw Error('Wrong signing key');
const source=process.env.NEWS_FILE||path.join(root,'src/updates.rs');
const block=fs.readFileSync(source,'utf8').match(/const NEWS[^=]*= \[([\s\S]*?)\n\];/)[1];
const news=[...block.matchAll(/\("(?:[^"\\]|\\.)*",\s*("(?:[^"\\]|\\.)*")\)/g)].map(m=>'- '+JSON.parse(m[1]));
process.stdout.write(`### Windows 10 / 11 · x64

Download **GhostTools-Setup.exe** below and run it. Installed copies update themselves.

### What's new

${news.join('\n')}

**GhostTools-Setup.exe** SHA-256 \`${digest}\`

<!-- GhostTools-Signature: ${signature.toString('base64')} -->
`);
