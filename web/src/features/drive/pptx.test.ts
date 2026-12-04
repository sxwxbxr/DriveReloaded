import JSZip from 'jszip'
import { describe, expect, it } from 'vitest'
import { readDeck } from './pptx'

const NS = 'xmlns:a="a" xmlns:p="p" xmlns:r="r"'
const rels = (items: [string, string, string][]) =>
  `<Relationships>${items.map(([id, type, target]) => `<Relationship Id="${id}" Type="x/${type}" Target="${target}"/>`).join('')}</Relationships>`
const shape = (ph: string, xfrm: string, body = '') => `<p:sp><p:nvSpPr><p:nvPr>${ph}</p:nvPr></p:nvSpPr><p:spPr>${xfrm}</p:spPr>${body}</p:sp>`
const xfrm = (x: number, y: number, w: number, h: number) => `<a:xfrm><a:off x="${x}" y="${y}"/><a:ext cx="${w}" cy="${h}"/></a:xfrm>`

async function deck() {
  const zip = new JSZip()
  zip.file('ppt/presentation.xml', `<p:presentation ${NS}><p:sldIdLst><p:sldId r:id="rId2"/></p:sldIdLst><p:sldSz cx="1000" cy="500"/></p:presentation>`)
  zip.file('ppt/_rels/presentation.xml.rels', rels([['rId2', 'slide', 'slides/slide1.xml']]))
  zip.file(
    'ppt/slides/slide1.xml',
    `<p:sld ${NS}><p:cSld><p:spTree>` +
      // Titel ohne eigene Lage und Ausrichtung: kommen aus Layout und Master.
      shape('<p:ph type="title"/>', '', '<p:txBody><a:p><a:r><a:rPr sz="4000" b="1"/><a:t>Quartal</a:t></a:r></a:p></p:txBody>') +
      shape('', xfrm(100, 250, 400, 100), '<p:txBody><a:p><a:r><a:t>Umsatz </a:t></a:r><a:r><a:t>steigt</a:t></a:r></a:p></p:txBody>') +
      shape('', xfrm(0, 0, 10, 10), '<p:txBody><a:p/></p:txBody>') +
      `<p:pic><p:blipFill><a:blip r:embed="rId3"/></p:blipFill><p:spPr>${xfrm(500, 0, 500, 500)}</p:spPr></p:pic>` +
      `<p:pic><p:blipFill><a:blip r:embed="rId4"/></p:blipFill><p:spPr>${xfrm(0, 0, 1, 1)}</p:spPr></p:pic>` +
      `</p:spTree></p:cSld></p:sld>`,
  )
  zip.file('ppt/slides/_rels/slide1.xml.rels', rels([['rId1', 'slideLayout', '../slideLayouts/layout1.xml'], ['rId3', 'image', '../media/Küche 1.png'], ['rId4', 'image', '../media/b.emf']]))
  zip.file('ppt/slideLayouts/layout1.xml', `<p:sldLayout ${NS}><p:cSld><p:spTree>${shape('<p:ph type="title"/>', xfrm(0, 0, 1000, 100))}</p:spTree></p:cSld></p:sldLayout>`)
  zip.file('ppt/slideLayouts/_rels/layout1.xml.rels', rels([['rId1', 'slideMaster', '../slideMasters/master1.xml']]))
  zip.file(
    'ppt/slideMasters/master1.xml',
    `<p:sldMaster ${NS}><p:cSld><p:spTree/></p:cSld><p:txStyles>` +
      '<p:titleStyle><a:lvl1pPr algn="ctr"><a:defRPr sz="4400"/></a:lvl1pPr></p:titleStyle>' +
      '<p:otherStyle><a:lvl1pPr><a:defRPr sz="2400"/></a:lvl1pPr></p:otherStyle></p:txStyles></p:sldMaster>',
  )
  zip.file('ppt/media/Küche 1.png', 'PNG')
  zip.file('ppt/media/b.emf', 'EMF')
  return readDeck(await zip.generateAsync({ type: 'arraybuffer' }))
}

describe('readDeck', () => {
  it('reads text with inherited position and style, and images as data URLs', async () => {
    const { ratio, slides } = await deck()
    expect(ratio).toBe(2)
    expect(slides).toHaveLength(1)
    expect(slides[0]).toEqual([
      { kind: 'text', box: { x: 0, y: 0, w: 1, h: 0.2 }, paragraphs: [{ text: 'Quartal', size: (40 * 12700) / 1000, bold: true, align: 'center' }] },
      { kind: 'text', box: { x: 0.1, y: 0.5, w: 0.4, h: 0.2 }, paragraphs: [{ text: 'Umsatz steigt', size: (24 * 12700) / 1000, bold: false, align: 'left' }] },
      { kind: 'image', box: { x: 0.5, y: 0, w: 0.5, h: 1 }, src: `data:image/png;base64,${btoa('PNG')}` },
    ])
  })

  it('rejects files that are not a presentation', async () => {
    const zip = new JSZip()
    zip.file('word/document.xml', '<w/>')
    await expect(readDeck(await zip.generateAsync({ type: 'arraybuffer' }))).rejects.toThrow('Teil fehlt')
  })
})
