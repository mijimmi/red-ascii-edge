// Runs the Rust helper behind the interface the Node bridge had, so the Node version's tests can check it.
const { spawn } = require('child_process'), fs = require('fs'), path = require('path');
const EXE = process.env.HELPER_EXE;
function createBridge({ home, pipes, api, cdn, retry }) {
  const child = spawn(EXE, ['--test', JSON.stringify({ home, pipes, api, cdn, retry })], { stdio: ['ignore', 'pipe', 'inherit'] });
  return new Promise((done, fail) => {
    child.on('exit', (code) => { child.gone = true; fail(new Error('exit ' + code)); });
    let out = '';
    child.stdout.on('data', (d) => { out += d; const m = /port (\d+)/.exec(out); if (m) done({ port: +m[1], stop: () => child.kill(), child }); });
  });
}
const writeConfig = (home, cfg) => fs.writeFileSync(path.join(home, 'config.json'), JSON.stringify(cfg));
module.exports = { createBridge, writeConfig };
