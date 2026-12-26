// Optional artwork export. Builds use the checked-in assets. See docs/PRESS.md.
const { Resvg } = require('@resvg/resvg-js')
const { readFileSync, writeFileSync } = require('node:fs')
const { resolve } = require('node:path')
process.chdir(resolve(__dirname, '../..'))

const svg = readFileSync('assets/icons/nefkon.svg', 'utf8')
const defs = svg.match(/<defs>([\s\S]*?)<\/defs>/)[1]
const letter = svg.match(/id="letter"[^>]+d="([^"]+)"/)[1]
const resources = 'apps/android/app/src/main/res/drawable-nodpi/'

function render(file, w, h, content, resources = defs) {
    const source = `<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"
        width="${w}" height="${h}" viewBox="0 0 ${w} ${h}"><defs>${resources}</defs>${content}</svg>`
    writeFileSync(file, new Resvg(source, { font: { loadSystemFonts: false } }).render().asPng())
}

// Android supplies the outer mask. Leave the index dot inside the 66 dp safe circle.
const optics = defs.replace(/<g id="case">[\s\S]*?<\/g>/, '<g id="case"/>')
render(resources + 'optics.png', 432, 432,
    '<use xlink:href="#master" transform="translate(88 88)"/>', optics)
render(resources + 'monochrome.png', 432, 432, `
    <g transform="translate(216 216)" fill="white">
      <circle r="96" fill="none" stroke="white" stroke-width="10"/>
      <path fill-rule="evenodd" d="M-79 0a79 79 0 1 0 158 0a79 79 0 1 0 -158 0Z ${letter}"/>
      <circle cx="79" cy="-79" r="9"/>
    </g>`)
writeFileSync(resources + 'nefkon.png', readFileSync('assets/icons/nefkon.png'))

// The lettering and before/after scene are the original ImageGen artwork.
// Composite the master mark from the same SVG used by the desktop apps.
const art = readFileSync('assets/press/grading.png')
const width = art.readUInt32BE(16)
const height = art.readUInt32BE(20)
render('docs/media/cover.png', width, height, `
    <image width="${width}" height="${height}" xlink:href="data:image/png;base64,${art.toString('base64')}"/>
    <use xlink:href="#master" transform="translate(406 168) scale(.59)"/>`)
