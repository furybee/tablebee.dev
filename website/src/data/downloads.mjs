export const platforms = [
  { name: 'macOS', icon: 'apple', builds: [
    { key: 'macos-arm64', label: 'Apple Silicon', format: 'DMG', extension: 'dmg', artifact: 'tablebee-macos-arm64' },
    { key: 'macos-x64', label: 'Intel', format: 'DMG', extension: 'dmg', artifact: 'tablebee-macos-x64' },
  ] },
  { name: 'Windows', icon: 'windows', builds: [
    { key: 'windows-x64', label: 'x64', format: 'EXE', extension: 'exe', artifact: 'tablebee-windows-x64' },
  ] },
  { name: 'Linux', icon: 'linux', builds: [
    { key: 'linux-appimage', label: 'x64', format: 'AppImage', extension: 'AppImage', artifact: 'tablebee-linux-x64' },
    { key: 'linux-deb', label: 'x64', format: 'DEB', extension: 'deb', artifact: 'tablebee-linux-x64' },
  ] },
];

export const versionPattern = /^\d+\.\d+\.\d+(?:-[A-Za-z0-9.-]+)?$/;

const releasePath = /^\/releases\/[0-9][A-Za-z0-9.-]+\/[A-Za-z0-9][A-Za-z0-9._-]+$/;

export function resolveDownloads(release) {
  if (!release || typeof release.builds !== 'object' || release.builds === null) {
    throw new Error('Invalid manifest');
  }
  if (typeof release.version !== 'string' || !versionPattern.test(release.version)) return;

  const assets = new Map();
  let needsMacInstructions = false;
  for (const platform of platforms) {
    for (const build of platform.builds) {
      const offered = release.builds[build.key];
      const url = offered?.url;
      if (typeof url !== 'string' || !url.endsWith(`.${build.extension}`) || !releasePath.test(url)) continue;
      assets.set(build.key, url);
      if (build.extension === 'dmg' && offered.notarized !== true) needsMacInstructions = true;
    }
  }
  const commit = typeof release.commit === 'string' && /^[a-f0-9]{40}$/.test(release.commit) ? release.commit : undefined;
  return { version: release.version, assets, needsMacInstructions, commit };
}

export function selectDownload(desktop, assets) {
  if (!desktop || desktop.bitness === '32') return;

  const { os, architecture } = desktop;
  if (os === 'macos') {
    // The macOS user-agent string can say Intel even on Apple Silicon.
    const build = { arm: 'macos-arm64', x86: 'macos-x64' }[architecture];
    return assets.has(build) ? build : undefined;
  }
  if (architecture && architecture !== 'x86') return;
  if (os === 'windows' && assets.has('windows-x64')) return 'windows-x64';
  if (os === 'linux') return ['linux-appimage', 'linux-deb'].find(build => assets.has(build));
}
