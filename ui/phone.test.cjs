'use strict';
const fs = require('node:fs');
const vm = require('node:vm');
const assert = require('node:assert/strict');
const test = require('node:test');
const script = fs.readFileSync(__dirname + '/phone.html', 'utf8').split('<script>')[1].split('</script>')[0];

test('phone refreshes downloads and accepts more files during uploads', async () => {
  class Element {
    constructor() { this.children = []; }
    set textContent(value) { this.text = value; this.children = []; }
    get textContent() { return this.text; }
    append(...children) { this.children.push(...children); }
  }
  const elements = {}, uploads = [];
  const by = id => elements[id] ??= new Element();
  let revision = 1, files = [{name:'one', id:0, size:8}];
  const ctx = vm.createContext({
    document: {
      documentElement:{}, getElementById:by, createElement:()=>new Element(),
      addEventListener(){}
    },
    window:{addEventListener(){}}, navigator:{language:'cs'}, AbortController,
    setTimeout(){}, clearTimeout(){}, setInterval(){},
    async fetch(path, options) {
      assert.equal(path, 'files');
      const changed = Number(options.headers['X-Revision']) !== revision;
      return {ok:true, json:async()=>({revision, files:changed ? files : null, seconds:800})};
    },
    XMLHttpRequest:class {
      constructor(){ this.upload = {}; }
      open(method, path){ this.path = path; }
      setRequestHeader(){}
      send(){ uploads.push(this); }
      abort(){ this.onabort(); this.onloadend(); }
    }
  });
  vm.runInContext(script,ctx);
  await new Promise(resolve=>setImmediate(resolve));
  const refresh = () => vm.runInContext('connect()',ctx);
  const links = () => by('list').children.map(row=>row.children[1].href);
  assert.deepEqual(links(), ['file/0']);
  await refresh();
  assert.deepEqual(links(), ['file/0']);
  by('pick').onchange({target:{files:[{name:'a'}, {name:'b'}]}});
  by('pick').onchange({target:{files:[{name:'c'}]}});
  assert.equal(uploads.length,2);
  assert.equal(by('send').disabled,false);
  files = [{name:'new',id:2,size:124}];
  revision++;
  await refresh();
  assert.deepEqual(links(), ['file/2']);
  uploads[0].status = 201;
  uploads[0].responseText = '{"name":"a (1)"}';
  uploads[0].onloadend();
  assert.equal(uploads[2].path,'upload/c');
  assert.match(by('status').textContent,/a \(1\)/);
  by('cancel').onclick();
  assert.ok(by('bar').hidden);
  assert.ok(by('cancel').hidden);
  files = [];
  revision++;
  await refresh();
  assert.deepEqual(links(), []);
});
