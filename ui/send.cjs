// An open stdin belongs to the GhostTools process. Never outlive the sender.
const fs = require('node:fs');
const http = require('node:http');
const https = require('node:https');
const path = require('node:path');
function transfer(url, file, size, report) {
  return new Promise((resolve, reject) => {
    const name = path.basename(file);
    const encoded = encodeURIComponent(name).replace(/['()*]/g, c => '%' + c.charCodeAt(0).toString(16));
    const fallback = name.replace(/[^A-Za-z0-9._ -]/g, '_');
    const fd = fs.openSync(file, 'r');
    const before = fs.fstatSync(fd);
    if (!before.isFile() || !size || before.size !== size) {
      fs.closeSync(fd);
      throw new Error('changed');
    }
    const input = fs.createReadStream(file, {fd, end: size - 1, highWaterMark: 131072});
    let status = '', started = false, done = false, last = 0;
    const client = url.startsWith('https:') ? https : http;
    const req = client.request(url, {
      method: 'PUT',
      headers: {
        'Content-Type': 'application/octet-stream',
        'Content-Length': String(size),
        'Content-Disposition': 'attachment; filename="' + fallback + '"; filename*=UTF-8\'\'' + encoded,
        'Cache-Control': 'no-store'
      }
    });
    let timer = setTimeout(() => finish('timeout'), 30000);
    function finish(error) {
      if (done) return;
      done = true;
      clearTimeout(timer);
      input.destroy();
      req.destroy();
      if (error) reject(new Error(error));
      else resolve();
    }
    req.on('error', () => finish('network'));
    input.on('error', () => finish('read'));
    req.on('response', res => {
      if (res.statusCode !== 200) return finish('server');
      res.on('error', () => finish('network'));
      res.setEncoding('utf8');
      res.on('data', chunk => {
        status += chunk;
        if (status.length > 16384 || /\[ERROR\]|aborted/i.test(status)) return finish('aborted');
        if (!started && status.includes('Waiting for') && !status.includes('Start sending')) {
          clearTimeout(timer);
          timer = setTimeout(() => finish('expired'), 30 * 60 * 1000);
          report('waiting');
        }
        if (!started && status.includes('Start sending')) {
          started = true;
          clearTimeout(timer);
          if (fs.fstatSync(fd).mtimeMs !== before.mtimeMs) return finish('changed');
          report('sending');
          req.setTimeout(180000, () => finish('timeout'));
          input.on('data', () => {
            if (Date.now() - last >= 250) {
              last = Date.now();
              report(String(input.bytesRead));
            }
          });
          input.pipe(req);
        }
      });
      res.on('end', () => finish(started && input.bytesRead === size && status.includes('received successfully') ? null : 'aborted'));
    });
    // The relay streams its status before the response ends. Wait for GET
    // before reading any data, including for files smaller than a TCP buffer.
    req.flushHeaders();
  });
}
module.exports = transfer;
