import { execFileSync } from 'node:child_process';
import { createHash, randomUUID } from 'node:crypto';
import { createReadStream, mkdtempSync, mkdirSync, readdirSync, rmSync, copyFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { platforms, versionPattern } from '../src/data/downloads.mjs';

const repository = 'furybee/tablebee.dev';
const host = 'dev@forge';
const remoteRoot = '/data/projects/beebot/tablebee/downloads';
const [runId, option, ...extra] = process.argv.slice(2);
const publishAvailable = option === '--available';
if (extra.length || (option && !publishAvailable) || !/^\d+$/.test(runId ?? '')) {
  throw new Error('Usage: node website/scripts/publish-downloads.mjs RUN_ID [--available]');
}

const read = (command, args) => execFileSync(command, args, { encoding: 'utf8' });
const gh = (...args) => read('gh', args);
const run = JSON.parse(gh('run', 'view', runId, '-R', repository, '--json', 'workflowName,headBranch,headSha,status,conclusion,event,jobs'));
if (run.workflowName !== 'TableBee builds' ||
  !['develop', 'main'].includes(run.headBranch) || !['push', 'workflow_dispatch'].includes(run.event) ||
  !/^[a-f0-9]{40}$/.test(run.headSha)) throw new Error('Choose a TableBee build from develop or main.');
if (!publishAvailable && (run.status !== 'completed' || run.conclusion !== 'success')) {
  throw new Error('Wait for a successful workflow, or use --available for completed platforms.');
}
const encodedConfig = gh('api', `repos/${repository}/contents/src-tauri/tauri.conf.json?ref=${run.headSha}`, '--jq', '.content');
const { version } = JSON.parse(Buffer.from(encodedConfig, 'base64').toString('utf8'));
if (typeof version !== 'string' || !versionPattern.test(version)) throw new Error('Invalid TableBee version.');

const jobs = {
  'tablebee-macos-arm64': 'macOS Apple Silicon',
  'tablebee-macos-x64': 'macOS Intel',
  'tablebee-windows-x64': 'Windows x64',
  'tablebee-linux-x64': 'Linux x64',
};
const formats = platforms.flatMap(({ builds }) => builds);
const available = formats.filter(({ artifact }) => run.jobs.some(job => job.name === jobs[artifact] && job.conclusion === 'success'));
if (!available.length) throw new Error('No installer jobs have succeeded yet.');
const partial = available.length !== formats.length;
const releaseSuffix = partial ? `-${available.map(({ key }) => key).join('-')}` : '';
const release = `${version}-${run.headSha.slice(0, 7)}${releaseSuffix}`;
const remoteStage = `${remoteRoot}/.incoming-${randomUUID()}`;
const temp = mkdtempSync(join(tmpdir(), 'tablebee-downloads-'));
const ssh = (script) => execFileSync('ssh', ['-o', 'BatchMode=yes', host, 'sh -se'], { input: script, stdio: ['pipe', 'inherit', 'inherit'] });
const artifactNames = new Set(available.map(({ artifact }) => artifact));

try {
  const artifacts = join(temp, 'artifacts');
  for (const artifact of artifactNames) {
    execFileSync('gh', ['run', 'download', runId, '-R', repository, '--dir', join(artifacts, artifact), '--name', artifact], { stdio: 'inherit' });
  }
  const stage = join(temp, 'upload');
  const packages = join(stage, 'packages');
  mkdirSync(packages, { recursive: true });
  const builds = {};
  const sums = [];
  for (const { key, extension, artifact } of available) {
    const root = join(artifacts, artifact);
    const matching = readdirSync(root, { recursive: true, withFileTypes: true })
      .filter(entry => entry.isFile() && entry.name.endsWith(`.${extension}`));
    if (matching.length !== 1) throw new Error(`Expected one .${extension} in ${artifact}.`);
    const name = `tablebee-${version}-${key}.${extension}`;
    const target = join(packages, name);
    copyFileSync(join(matching[0].parentPath, matching[0].name), target);
    const hash = createHash('sha256');
    let bytes = 0;
    for await (const chunk of createReadStream(target)) {
      hash.update(chunk);
      bytes += chunk.length;
    }
    if (!bytes) throw new Error(`Empty package in ${artifact}.`);
    const sha256 = hash.digest('hex');
    builds[key] = { url: `/releases/${release}/${name}`, sha256, bytes };
    sums.push(`${sha256}  ${name}\n`);
  }
  writeFileSync(join(packages, 'SHA256SUMS'), sums.join(''));
  writeFileSync(join(stage, 'latest.json'), JSON.stringify({ version, commit: run.headSha, builds }, null, 2) + '\n');

  ssh(`install -d -m 755 '${remoteRoot}'\nmkdir -m 755 '${remoteStage}'`);
  try {
    execFileSync('rsync', ['-a', '-e', 'ssh -o BatchMode=yes', `${stage}/`, `${host}:${remoteStage}/`], { stdio: 'inherit' });
    ssh(`
      cd '${remoteRoot}'
      exec 9> .publish.lock
      flock -x 9
      ${partial ? `if test -f latest.json; then
        jq -e --slurpfile next '${remoteStage}/latest.json' '
          .version == null or (.commit == $next[0].commit and
            ((.builds | keys) - ($next[0].builds | keys) | length) == 0)
        ' latest.json >/dev/null || { echo 'A partial build cannot replace the current downloads.' >&2; exit 1; }
      fi` : ''}
      (cd '${remoteStage}/packages' && sha256sum --check SHA256SUMS)
      if test -d '${release}'; then
        cmp '${remoteStage}/packages/SHA256SUMS' '${release}/SHA256SUMS'
        (cd '${release}' && sha256sum --check SHA256SUMS)
      else
        mv -T '${remoteStage}/packages' '${release}'
      fi
      mv -fT '${remoteStage}/latest.json' latest.json
    `);
  } finally {
    ssh(`rm -rf -- '${remoteStage}'`);
  }
  console.log(`Published ${release} at https://tablebee.dev/releases/latest.json`);
} finally {
  rmSync(temp, { force: true, recursive: true });
}
