// Builds the native editor (apps/native, GPUI) for the system it runs on.
//
//   node scripts/build-native.mjs            the editor alone, see below
//   node scripts/build-native.mjs --linux    on Linux: also the .deb and the portable folder
//
// What the editor alone is, by system:
//
//   Windows   apps/native/target/release/uwunotes.exe          (x64 or ARM64, the host's)
//   macOS     target/release/native-app/UwUNotes.app           universal, ad-hoc signed
//   Linux     apps/native/target/release/uwunotes
//
// `node scripts/build-setup.mjs --native` packs that into the setup instead of
// the Tauri editor: same setup, same file names, same update signatures. That
// is the whole switch from the Tauri app to the native one at release time.
//
// The Linux packages carry the same names, package and paths as the Tauri
// ones (`uwunotes`, /usr/bin/uwunotes), so the AUR package and the pacman
// repository repack them unchanged (scripts/aur.mjs --native) and dpkg simply
// replaces the Tauri .deb:
//
//   target/release/UwUNotes-<version>-linux-<x86_64|aarch64>.deb
//   target/release/UwUNotes-linux-<x64|arm64>-portable.tar.gz
//
// No .rpm yet. Nothing here signs: the release signs in a job of its own.

import { execFileSync } from 'node:child_process';
import {
  chmodSync,
  copyFileSync,
  existsSync,
  mkdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';

import { APP, PACKAGE } from './release-files.mjs';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const native = join(root, 'apps', 'native');
const icons = join(root, 'apps', 'desktop', 'src-tauri', 'icons');
const release = join(root, 'target', 'release');

function fail(message) {
  console.error(`\n✗ ${message}`);
  process.exit(1);
}

/** The version in apps/native/Cargo.toml. */
export function nativeVersion() {
  const manifest = readFileSync(join(native, 'Cargo.toml'), 'utf8');
  const version = /^\s*\[package\][^[]*?^version\s*=\s*"([^"]+)"/ms.exec(manifest)?.[1];
  if (!version) fail('apps/native/Cargo.toml has no version.');
  return version;
}

const cargo = (args) =>
  execFileSync('cargo', ['build', '--release', '--locked', ...args], {
    cwd: native,
    stdio: 'inherit',
  });

/** The Info.plist the setup reads (identifier, version) and Finder needs. */
function infoPlist(version) {
  const types = ['public.text', 'public.data']
    .map((type) => `\t\t\t\t<string>${type}</string>`)
    .join('\n');
  return `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
\t<key>CFBundleDevelopmentRegion</key>
\t<string>de</string>
\t<key>CFBundleExecutable</key>
\t<string>uwunotes-desktop</string>
\t<key>CFBundleIconFile</key>
\t<string>icon</string>
\t<key>CFBundleIdentifier</key>
\t<string>app.uwunotes.desktop</string>
\t<key>CFBundleName</key>
\t<string>${APP}</string>
\t<key>CFBundleDisplayName</key>
\t<string>${APP}</string>
\t<key>CFBundlePackageType</key>
\t<string>APPL</string>
\t<key>CFBundleShortVersionString</key>
\t<string>${version}</string>
\t<key>CFBundleVersion</key>
\t<string>${version}</string>
\t<key>LSApplicationCategoryType</key>
\t<string>public.app-category.developer-tools</string>
\t<key>LSMinimumSystemVersion</key>
\t<string>10.15.7</string>
\t<key>NSHighResolutionCapable</key>
\t<true/>
\t<key>CFBundleDocumentTypes</key>
\t<array>
\t\t<dict>
\t\t\t<key>CFBundleTypeName</key>
\t\t\t<string>Text</string>
\t\t\t<key>CFBundleTypeRole</key>
\t\t\t<string>Editor</string>
\t\t\t<key>LSHandlerRank</key>
\t\t\t<string>Alternate</string>
\t\t\t<key>LSItemContentTypes</key>
\t\t\t<array>
${types}
\t\t\t</array>
\t\t</dict>
\t</array>
</dict>
</plist>
`;
}

/**
 * Builds the editor and returns what the setup packs: the executable, or on
 * macOS the app bundle.
 */
export function buildNative() {
  const version = nativeVersion();
  console.log(`\n▸ Building the native UwUNotes ${version}`);

  if (process.platform !== 'darwin') {
    cargo([]);
    const exe = join(
      native,
      'target',
      'release',
      process.platform === 'win32' ? 'uwunotes.exe' : 'uwunotes',
    );
    if (!existsSync(exe)) fail(`The build left no ${exe}.`);
    return exe;
  }

  // Both processors, joined with lipo: one bundle for every Mac, like the Tauri app.
  const halves = ['aarch64-apple-darwin', 'x86_64-apple-darwin'].map((target) => {
    cargo(['--target', target]);
    return join(native, 'target', target, 'release', 'uwunotes');
  });
  const bundle = join(release, 'native-app', `${APP}.app`);
  rmSync(bundle, { force: true, recursive: true });
  mkdirSync(join(bundle, 'Contents', 'MacOS'), { recursive: true });
  mkdirSync(join(bundle, 'Contents', 'Resources'), { recursive: true });
  // The setup and its tests know the executable by the Tauri app's name.
  const exe = join(bundle, 'Contents', 'MacOS', 'uwunotes-desktop');
  execFileSync('lipo', ['-create', '-output', exe, ...halves], { stdio: 'inherit' });
  const archs = execFileSync('lipo', ['-archs', exe], { encoding: 'utf8' }).trim().split(/\s+/);
  if (!archs.includes('x86_64') || !archs.includes('arm64'))
    fail(`${exe} carries ${archs}, not both.`);
  copyFileSync(join(icons, 'icon.icns'), join(bundle, 'Contents', 'Resources', 'icon.icns'));
  writeFileSync(join(bundle, 'Contents', 'Info.plist'), infoPlist(version));
  // Apple Silicon runs nothing unsigned; ad-hoc is what an unsigned Tauri build has too.
  execFileSync('codesign', ['--force', '--deep', '--sign', '-', bundle], { stdio: 'inherit' });
  return bundle;
}

/** The .desktop entry: the Tauri app's, filled in the way its bundler fills it. */
function desktopEntry() {
  return readFileSync(join(icons, '..', 'linux', `${PACKAGE}.desktop`), 'utf8')
    .replace('{{categories}}', 'Utility;TextEditor;Development;')
    .replace(/\{\{#if comment\}\}\n(.*)\n\{\{\/if\}\}\n/, '$1\n')
    .replace('{{comment}}', 'A text and code editor with cat ears')
    .replaceAll('{{exec}}', PACKAGE)
    .replace('{{icon}}', PACKAGE);
}

/** Shared-library packages the binary needs, by dpkg-shlibdeps. */
function debDepends(exe) {
  const scratch = join(release, 'shlibdeps');
  rmSync(scratch, { force: true, recursive: true });
  mkdirSync(join(scratch, 'debian'), { recursive: true });
  writeFileSync(
    join(scratch, 'debian', 'control'),
    `Source: ${PACKAGE}\n\nPackage: ${PACKAGE}\nArchitecture: any\n`,
  );
  const out = execFileSync('dpkg-shlibdeps', ['-O', exe], { cwd: scratch, encoding: 'utf8' });
  rmSync(scratch, { force: true, recursive: true });
  const found = /shlibs:Depends=(.*)/.exec(out)?.[1]?.trim();
  if (!found) fail(`dpkg-shlibdeps found nothing for ${exe}.`);
  // Loaded at run time, so no linker entry says so: GPUI draws with Vulkan.
  return `${found}, libvulkan1, libxkbcommon-x11-0`;
}

export function buildLinux(exe) {
  const version = nativeVersion();
  const arch = {
    x64: { rust: 'x86_64', deb: 'amd64', name: 'x64' },
    arm64: { rust: 'aarch64', deb: 'arm64', name: 'arm64' },
  }[process.arch];
  if (!arch) fail(`The Linux packages are built on x64 or arm64, not on ${process.arch}.`);

  // The files, laid out as they install.
  const tree = join(release, 'native-deb');
  rmSync(tree, { force: true, recursive: true });
  const put = (path, from, mode = 0o644) => {
    const to = join(tree, path);
    mkdirSync(dirname(to), { recursive: true });
    if (typeof from === 'string' && existsSync(from)) copyFileSync(from, to);
    else writeFileSync(to, from);
    chmodSync(to, mode);
  };
  put(`usr/bin/${PACKAGE}`, exe, 0o755);
  put(`usr/share/applications/${PACKAGE}.desktop`, desktopEntry());
  for (const [size, file] of [
    ['32x32', '32x32.png'],
    ['64x64', '64x64.png'],
    ['128x128', '128x128.png'],
    ['256x256', '128x128@2x.png'],
  ]) {
    put(`usr/share/icons/hicolor/${size}/apps/${PACKAGE}.png`, join(icons, file));
  }

  // A hyphen is Debian's revision separator; `~` sorts 3.0.0~beta.1 before 3.0.0.
  const installedKb = Math.ceil(statSync(exe).size / 1024) + 200;
  put(
    'DEBIAN/control',
    [
      `Package: ${PACKAGE}`,
      `Version: ${version.replace('-', '~')}`,
      `Architecture: ${arch.deb}`,
      'Maintainer: MinifyX <noreply@github.com>',
      `Installed-Size: ${installedKb}`,
      `Depends: ${debDepends(exe)}`,
      'Suggests: git',
      'Section: editors',
      'Priority: optional',
      'Homepage: https://github.com/MinifyX/UwUNotes-Client',
      'Description: A text and code editor with cat ears',
      ' UwUNotes, native: drawn on the GPU, no web view.',
      '',
    ].join('\n'),
  );

  const deb = join(release, `${APP}-${version}-linux-${arch.rust}.deb`);
  rmSync(deb, { force: true });
  // Whatever the umask: nothing in a package is group- or world-writable.
  execFileSync('chmod', ['-R', 'go-w', tree]);
  execFileSync('dpkg-deb', ['--root-owner-group', '-Zxz', '--build', tree, deb], {
    stdio: 'inherit',
  });
  rmSync(tree, { force: true, recursive: true });

  // The portable folder: the executable and a README. It never updates itself.
  const staging = join(release, 'native-portable');
  rmSync(staging, { force: true, recursive: true });
  const folder = join(staging, APP);
  mkdirSync(folder, { recursive: true });
  copyFileSync(exe, join(folder, PACKAGE));
  chmodSync(join(folder, PACKAGE), 0o755);
  copyFileSync(join(icons, '128x128.png'), join(folder, `${PACKAGE}.png`));
  writeFileSync(
    join(folder, 'README.txt'),
    [
      `${APP} ${version}, portable`,
      '',
      `Nothing to install. Start it from this folder: ./${PACKAGE}`,
      '',
      `This copy does not update itself. ${APP} tells you when there is a new`,
      'version; then download the portable archive again and replace this folder.',
      '',
      'https://github.com/MinifyX/UwUNotes-Client/releases/latest',
      '',
    ].join('\n'),
  );
  execFileSync('chmod', ['-R', 'go-w', staging]);
  const portable = join(release, `${APP}-linux-${arch.name}-portable.tar.gz`);
  execFileSync(
    'tar',
    ['--owner=0', '--group=0', '--numeric-owner', '-czf', portable, '-C', staging, APP],
    {
      stdio: 'inherit',
    },
  );
  rmSync(staging, { force: true, recursive: true });

  for (const file of [deb, portable]) console.log(`✧ ${file}`);
}

if (import.meta.main) {
  // Third-party build scripts run below; the update key stays out of reach.
  // Only here: build-setup.mjs imports this file and signs with that key.
  delete process.env.TAURI_SIGNING_PRIVATE_KEY;
  delete process.env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD;
  let values;
  try {
    ({ values } = parseArgs({ options: { linux: { type: 'boolean' } } }));
  } catch (error) {
    fail(`${error.message}\n  Usage: node scripts/build-native.mjs [--linux]`);
  }
  if (values.linux && process.platform !== 'linux') fail('--linux is for Linux.');
  mkdirSync(release, { recursive: true });
  const built = buildNative();
  if (values.linux) buildLinux(built);
  else console.log(`\n✧ ${built}`);
}
