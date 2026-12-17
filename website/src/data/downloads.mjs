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
