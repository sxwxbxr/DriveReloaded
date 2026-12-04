import type { Deck } from './pptx'
import styles from './SlideView.module.css'

/** Folien untereinander, jede im Seitenverhältnis der Präsentation; Lage und Schriftgrösse relativ zur Folie. */
export function SlideView({ deck, label }: { deck: Deck; label: string }) {
  return (
    <div className={styles.deck} tabIndex={0} role="region" aria-label={label}>
      {deck.slides.map((items, n) => (
        <section key={n} className={styles.slide} style={{ aspectRatio: deck.ratio }} aria-label={`Folie ${n + 1} von ${deck.slides.length}`}>
          {items.map((item, i) => {
            const { x, y, w, h } = item.box
            const place = { left: `${x * 100}%`, top: `${y * 100}%`, width: `${w * 100}%`, height: `${h * 100}%` }
            if (item.kind === 'image') return <img key={i} className={styles.item} style={place} src={item.src} alt="" />
            return (
              <div key={i} className={styles.item} style={place}>
                {item.paragraphs.map((p, j) => (
                  <p key={j} style={{ fontSize: `${p.size * 100}cqw`, fontWeight: p.bold ? 700 : undefined, textAlign: p.align }}>
                    {p.text || ' '}
                  </p>
                ))}
              </div>
            )
          })}
        </section>
      ))}
    </div>
  )
}
