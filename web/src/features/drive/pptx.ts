import JSZip from 'jszip'

/** Lage auf der Folie als Anteil von Breite und Höhe (0 bis 1). */
export interface Box {
  x: number
  y: number
  w: number
  h: number
}
export interface Paragraph {
  text: string
  /** Schriftgrösse als Anteil der Folienbreite. */
  size: number
  bold: boolean
  align: 'left' | 'center' | 'right'
}
export type SlideItem = { kind: 'text'; box: Box; paragraphs: Paragraph[] } | { kind: 'image'; box: Box; src: string }
export interface Deck {
  /** Breite durch Höhe. */
  ratio: number
  slides: SlideItem[][]
}

const IMAGE_TYPES: Record<string, string> = {
  png: 'image/png',
  jpg: 'image/jpeg',
  jpeg: 'image/jpeg',
  gif: 'image/gif',
  webp: 'image/webp',
  bmp: 'image/bmp',
}
const POINT_EMU = 12700

interface Part {
  doc: Document
  rels: Map<string, string>
}

/**
 * Liest Text und Bilder jeder Folie mit ihrer Lage. Farben, Hintergründe, Formen, Tabellen und
 * Diagramme fehlen; der Text steht dunkel auf weiss, damit er immer lesbar ist.
 * shortcut: nur Text und Bilder, ausbauen wenn Folien mit Tabellen oder Diagrammen oft vorkommen.
 */
export async function readDeck(data: Blob | ArrayBuffer): Promise<Deck> {
  const zip = await JSZip.loadAsync(data)
  const presentation = await readPart(zip, 'ppt/presentation.xml')
  const size = presentation.doc.getElementsByTagName('p:sldSz')[0]
  const width = Number(size?.getAttribute('cx')) || 12192000
  const height = Number(size?.getAttribute('cy')) || 6858000
  const slides: SlideItem[][] = []
  for (const id of presentation.doc.getElementsByTagName('p:sldId')) {
    const path = presentation.rels.get(id.getAttribute('r:id') ?? '')
    if (path) slides.push(await readSlide(zip, path, width, height))
  }
  return { ratio: width / height, slides }
}

async function readSlide(zip: JSZip, path: string, width: number, height: number): Promise<SlideItem[]> {
  const slide = await readPart(zip, path)
  // Platzhalter ohne eigene Lage erben sie vom Layout und dieses vom Master.
  const layout = await readLinked(zip, slide, 'slideLayout')
  const master = layout && (await readLinked(zip, layout, 'slideMaster'))
  const inherited = [layout, master].filter((part): part is Part => part !== null)
  const styles = { title: levelOne(master, 'p:titleStyle'), body: levelOne(master, 'p:bodyStyle'), other: levelOne(master, 'p:otherStyle') }
  const items: SlideItem[] = []

  const visit = async (parent: Element) => {
    for (const el of parent.children) {
      // shortcut: Gruppen werden ohne eigene Verschiebung gelesen, ausbauen wenn verschobene Gruppen falsch liegen.
      if (el.tagName === 'p:grpSp') await visit(el)
      const box = boxOf(el) ?? boxOf(placeholderIn(el, inherited))
      if (!box) continue
      const toBox = { x: box.x / width, y: box.y / height, w: box.w / width, h: box.h / height }
      if (el.tagName === 'p:sp') {
        const ph = el.getElementsByTagName('p:ph')[0]
        const style = !ph ? styles.other : /title/i.test(ph.getAttribute('type') ?? '') ? styles.title : styles.body
        const paragraphs = paragraphsOf(el, width, style)
        if (paragraphs.some((p) => p.text)) items.push({ kind: 'text', box: toBox, paragraphs })
      } else if (el.tagName === 'p:pic') {
        const src = await imageOf(zip, el, slide.rels)
        if (src) items.push({ kind: 'image', box: toBox, src })
      }
    }
  }
  const tree = slide.doc.getElementsByTagName('p:spTree')[0]
  if (tree) await visit(tree)
  return items
}

function boxOf(el: Element | undefined): { x: number; y: number; w: number; h: number } | null {
  const xfrm = el?.getElementsByTagName('a:xfrm')[0]
  const off = xfrm?.getElementsByTagName('a:off')[0]
  const ext = xfrm?.getElementsByTagName('a:ext')[0]
  if (!off || !ext) return null
  return { x: Number(off.getAttribute('x')), y: Number(off.getAttribute('y')), w: Number(ext.getAttribute('cx')), h: Number(ext.getAttribute('cy')) }
}

/** Gleicher Platzhalter im Layout oder Master: zuerst nach Nummer, sonst nach Art. */
function placeholderIn(el: Element, parts: Part[]): Element | undefined {
  const ph = el.getElementsByTagName('p:ph')[0]
  if (!ph) return undefined
  const idx = ph.getAttribute('idx')
  const type = ph.getAttribute('type') ?? 'body'
  for (const { doc } of parts) {
    const all = [...doc.getElementsByTagName('p:ph')]
    const match = all.find((other) => idx !== null && other.getAttribute('idx') === idx) ?? all.find((other) => (other.getAttribute('type') ?? 'body') === type)
    const shape = ancestor(match, 'p:sp')
    if (shape && boxOf(shape)) return shape
  }
  return undefined
}

function ancestor(el: Element | undefined, tagName: string): Element | undefined {
  for (let node = el?.parentElement; node; node = node.parentElement) if (node.tagName === tagName) return node
  return undefined
}

interface TextStyle {
  points: number
  align: string | null
}

/**
 * Grösse und Ausrichtung der ersten Ebene aus den Textstilen des Masters.
 * shortcut: Vorgaben aus Layout und tieferen Ebenen fehlen, ausbauen wenn Folien sichtbar abweichen.
 */
function levelOne(master: Part | null, tagName: string): TextStyle {
  const level = master?.doc.getElementsByTagName(tagName)[0]?.getElementsByTagName('a:lvl1pPr')[0]
  const points = Number(level?.getElementsByTagName('a:defRPr')[0]?.getAttribute('sz')) / 100
  return { points: points || (tagName === 'p:titleStyle' ? 44 : 18), align: level?.getAttribute('algn') ?? null }
}

function paragraphsOf(shape: Element, width: number, style: TextStyle): Paragraph[] {
  return [...shape.getElementsByTagName('a:p')].map((p) => {
    const props = p.getElementsByTagName('a:rPr')[0] ?? p.getElementsByTagName('a:endParaRPr')[0]
    const points = Number(props?.getAttribute('sz')) / 100 || style.points
    const algn = p.getElementsByTagName('a:pPr')[0]?.getAttribute('algn') ?? style.align
    return {
      text: [...p.getElementsByTagName('a:t')].map((t) => t.textContent).join(''),
      size: (points * POINT_EMU) / width,
      bold: props?.getAttribute('b') === '1',
      align: algn === 'ctr' ? 'center' : algn === 'r' ? 'right' : 'left',
    }
  })
}

async function imageOf(zip: JSZip, pic: Element, rels: Map<string, string>): Promise<string | null> {
  const path = rels.get(pic.getElementsByTagName('a:blip')[0]?.getAttribute('r:embed') ?? '')
  const type = IMAGE_TYPES[path?.split('.').pop()?.toLowerCase() ?? '']
  const file = path ? zip.file(path) : null
  // SVG bleibt aussen vor; ohne Typ (etwa EMF) kann der Browser das Bild nicht zeigen.
  if (!file || !type) return null
  return `data:${type};base64,${await file.async('base64')}`
}

async function readLinked(zip: JSZip, part: Part, kind: string): Promise<Part | null> {
  const path = part.rels.get(kind)
  return path ? readPart(zip, path) : null
}

/** Liest ein XML-Teil samt Beziehungen; diese sind nach Id und nach Art (letzter Teil des Typs) abgelegt. */
async function readPart(zip: JSZip, path: string): Promise<Part> {
  const doc = await readXml(zip, path)
  const rels = new Map<string, string>()
  const slash = path.lastIndexOf('/')
  const relsPath = `${path.slice(0, slash)}/_rels/${path.slice(slash + 1)}.rels`
  if (zip.file(relsPath)) {
    for (const rel of (await readXml(zip, relsPath)).getElementsByTagName('Relationship')) {
      if (rel.getAttribute('TargetMode') === 'External') continue
      // URL kodiert Leerzeichen und Umlaute; im ZIP stehen die Namen roh.
      const target = decodeURIComponent(new URL(rel.getAttribute('Target') ?? '', `file:///${path}`).pathname.slice(1))
      rels.set(rel.getAttribute('Id') ?? '', target)
      rels.set(rel.getAttribute('Type')?.split('/').pop() ?? '', target)
    }
  }
  return { doc, rels }
}

async function readXml(zip: JSZip, path: string): Promise<Document> {
  const file = zip.file(path)
  if (!file) throw new Error(`Teil fehlt: ${path}`)
  return new DOMParser().parseFromString(await file.async('string'), 'application/xml')
}
