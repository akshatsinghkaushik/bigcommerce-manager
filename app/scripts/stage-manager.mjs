#!/usr/bin/env node
/**
 * Copy the built manager binary into the app so tauri can bundle it.
 *
 * The resource path in tauri.conf.json has to be static, and the manager's file
 * name carries `.exe` on Windows, so the copy lands at one fixed name and the
 * app renames it when it installs itself on Windows.
 */
import { copyFileSync, mkdirSync, existsSync, chmodSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { join } from 'node:path';

const root = join(import.meta.dirname, '..', '..');
const target = join('src-tauri', 'bin', 'manager-bin');
const triple = process.env.TAURI_ENV_TARGET_TRIPLE || '';

// A universal app needs a universal helper too, or Intel Macs get an ARM
// manager they cannot start. Both slices are built per target by the caller.
if (triple === 'universal-apple-darwin') {
  const slices = ['aarch64-apple-darwin', 'x86_64-apple-darwin']
    .map((t) => join(root, 'target', t, 'release', 'bigcommerce-manager'));
  if (slices.every((path) => existsSync(path))) {
    mkdirSync(join('src-tauri', 'bin'), { recursive: true });
    execFileSync('lipo', ['-create', '-output', target, ...slices]);
    chmodSync(target, 0o755);
    console.log(`stage-manager: lipo ${slices.join(' + ')} -> ${target}`);
    process.exit(0);
  }
  console.error('stage-manager: universal build needs both arches:');
  for (const path of slices) console.error(`  cargo build --release --target ${path.split('/target/')[1].split('/')[0]}`);
  process.exit(1);
}

// The Tauri CLI exports TAURI_ENV_TARGET_TRIPLE for native builds too, so a
// triple equal to the host may still have been built into target/release.
const arch = process.arch === 'arm64' ? 'aarch64' : 'x86_64';
const hostTriple = process.platform === 'darwin'
  ? `${arch}-apple-darwin`
  : process.platform === 'win32'
    ? `${arch}-pc-windows-msvc`
    : `${arch}-unknown-linux-gnu`;
const name = (triple || hostTriple).includes('windows') ? 'bigcommerce-manager.exe' : 'bigcommerce-manager';

// An explicit cross-target must use that target's build; a native build may
// fall back to the host's own target directory.
const candidates = [
  ...(triple ? [join(root, 'target', triple, 'release', name)] : []),
  ...(!triple || triple === hostTriple ? [join(root, 'target', 'release', name)] : []),
];

const source = candidates.find((path) => existsSync(path));
if (!source) {
  console.error(triple
    ? `stage-manager: build the manager for ${triple} first: cargo build --release --target ${triple} (repository root)`
    : 'stage-manager: build the manager first: cargo build --release (repository root)');
  process.exit(1);
}
mkdirSync(join('src-tauri', 'bin'), { recursive: true });
copyFileSync(source, target);
console.log(`stage-manager: ${source} -> ${target}`);
