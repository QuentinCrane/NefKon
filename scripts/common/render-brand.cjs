// Compose Android and press artwork from the desktop SVG. See docs/PRESS.md.
const { readFileSync, writeFileSync } = require('node:fs')
const { resolve } = require('node:path')

function renderBrand(render, icon, menu) {
    const svg = readFileSync('assets/icons/nefkon.svg', 'utf8')
    const defs = svg.match(/<defs>([\s\S]*?)<\/defs>/)[1]
    const resources = 'apps/android/app/src/main/res/drawable-nodpi/'
    function compose(w, h, content) {
        return render(`<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"
            width="${w}" height="${h}" viewBox="0 0 ${w} ${h}"><defs>${defs}</defs>${content}</svg>`)
    }

    // 108 dp at 4x. Both layers fit inside the central 66 dp safe circle.
    const layer = id => compose(432, 432, `<use xlink:href="#${id}" transform="translate(88 88)"/>`)
    // Match the 720 x 246 Windows installer header at 3x.
    const lettering = readFileSync('assets/press/wordmark.svg', 'utf8').match(/<g id="wordmark"[\s\S]*?<\/g>/)[0]
    const cover = compose(2160, 738, `
        <defs>
          ${lettering}
          <linearGradient id="paper" x1=".15" y1="0" x2=".8" y2="1">
            <stop stop-color="#242529"/><stop offset="1" stop-color="#111215"/>
          </linearGradient>
          <linearGradient id="fold" x1="0" y1="0" x2=".8" y2="1">
            <stop stop-color="#fff" stop-opacity=".08"/><stop offset="1" stop-color="#fff" stop-opacity="0"/>
          </linearGradient>
          <path id="plane" d="M0 0H235L-134 738H-369Z"/>
        </defs>
        <rect width="2160" height="738" fill="url(#paper)"/>
        <g fill="url(#fold)">
          <use xlink:href="#plane" x="64"/>
          <use xlink:href="#plane" x="314" opacity=".56"/>
          <use xlink:href="#plane" x="564" opacity=".24"/>
          <g transform="rotate(180 1080 369)">
            <use xlink:href="#plane" x="64"/>
            <use xlink:href="#plane" x="314" opacity=".56"/>
            <use xlink:href="#plane" x="564" opacity=".24"/>
          </g>
        </g>
        <g transform="translate(512 281) scale(1.74)">
          <use xlink:href="#sheets" transform="translate(-22 -52) scale(.8)"/>
          <use xlink:href="#wordmark" x="194" color="#f8f8f6"/>
        </g>`)
    const foreground = layer('sheets')
    const monochrome = layer('monochrome')
    writeFileSync(resources + 'launcher_foreground.png', foreground)
    writeFileSync(resources + 'monochrome.png', monochrome)
    writeFileSync(resources + 'nefkon.png', icon)
    writeFileSync(resources + 'nefkon_mark.png', menu)
    writeFileSync('docs/media/cover.png', cover)
}

module.exports = renderBrand

// Windows maintainers can still export only these assets without librsvg.
if (require.main === module) {
    const { Resvg } = require('@resvg/resvg-js')
    process.chdir(resolve(__dirname, '../..'))
    renderBrand(source => new Resvg(source, { font: { loadSystemFonts: false } }).render().asPng(),
        readFileSync('assets/icons/nefkon.png'), readFileSync('assets/icons/nefkon-menu.png'))
}
