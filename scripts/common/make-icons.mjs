// Maintainer tool only. Builds use the checked-in exports.
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import renderBrand from './render-brand.cjs';

process.chdir(fileURLToPath(new URL('../../', import.meta.url)));

function render(px, mac = false) {
    const layer = px <= 16 ? 'size16' : px <= 32 ? 'size32' : px <= 64 ? 'size64' : 'master';
    const size = String(mac ? px * 0.8 : px);
    const args = ['--export-id', layer, '-w', size, '-h', size];
    if (mac) {
        const margin = String(px * 0.1);
        args.push('--page-width', String(px), '--page-height', String(px), '--left', margin, '--top', margin);
    }
    return execFileSync('rsvg-convert', [...args, 'assets/icons/nefkon.svg']);
}

// ICO directory followed by native PNG entries. The size byte 0 represents 256.
const sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256];
const images = sizes.map(px => render(px));
const menu = execFileSync('rsvg-convert', ['--export-id', 'menu', '-w', '64', '-h', '64', 'assets/icons/nefkon.svg']);
const header = Buffer.alloc(6 + sizes.length * 16);
header.writeUInt16LE(1, 2);
header.writeUInt16LE(sizes.length, 4);
let offset = header.length;
for (const [i, png] of images.entries()) {
    const entry = 6 + i * 16;
    header[entry] = header[entry + 1] = sizes[i] % 256;
    header.writeUInt16LE(1, entry + 4);
    header.writeUInt16LE(32, entry + 6);
    header.writeUInt32LE(png.length, entry + 8);
    header.writeUInt32LE(offset, entry + 12);
    offset += png.length;
}
// Render every requested platform export before replacing any existing asset.
let icns;
if (process.platform === 'darwin') {
    const dir = mkdtempSync(join(tmpdir(), 'nefkon-icon-'));
    try {
        const set = join(dir, 'NefKon.iconset');
        mkdirSync(set);
        for (const size of [16, 32, 128, 256, 512]) {
            for (const scale of [1, 2]) {
                const suffix = scale === 2 ? '@2x' : '';
                writeFileSync(join(set, `icon_${size}x${size}${suffix}.png`), render(size * scale, true));
            }
        }
        const output = join(dir, 'NefKon.icns');
        execFileSync('iconutil', ['-c', 'icns', set, '-o', output]);
        icns = readFileSync(output);
    } finally {
        rmSync(dir, { recursive: true, force: true });
    }
} else {
    console.log('Run on macOS to update the ICNS export as well.');
}

const icon = images[sizes.indexOf(256)];
renderBrand(input => execFileSync('rsvg-convert', [], { input, maxBuffer: 16 * 1024 * 1024 }), icon, menu);
writeFileSync('packaging/windows/nefkon.ico', Buffer.concat([header, ...images]));
writeFileSync('assets/icons/nefkon.png', icon);
writeFileSync('assets/icons/nefkon-menu.png', menu);
if (icns) writeFileSync('packaging/macos/NefKon.icns', icns);
