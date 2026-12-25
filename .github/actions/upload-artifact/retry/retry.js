// Runs the actions/upload-artifact ../action.yml names, which the runner downloaded beside this repository's folder,
// through sharp/bin/network, with the inputs this action was given.
const { spawnSync } = require('node:child_process');
const { readFileSync } = require('node:fs');
const path = require('node:path');

const action = readFileSync(path.join(__dirname, '..', 'action.yml'), 'utf8');
const [, sha] = action.match(/uses: actions\/upload-artifact@([0-9a-f]{40})/);
const downloaded = path.join(process.env.RUNNER_WORKSPACE, '..', '_actions', 'actions', 'upload-artifact', sha);
const network = path.join(__dirname, '..', '..', '..', '..', 'sharp', 'bin', 'network');
const upload = path.join(downloaded, 'dist', 'upload', 'index.js');
const { status } = spawnSync('bash', [network, process.execPath, upload], { stdio: 'inherit' });
process.exit(status ?? 1);
