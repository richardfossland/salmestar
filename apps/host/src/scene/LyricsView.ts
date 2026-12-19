// Tekstblokk for én stemme: nåværende linje med stavelsesmarkør, og neste linje under.
import { Container, Graphics, Text } from "pixi.js";
import type { LineView } from "@salmestar/protocol";
import type { Rect } from "../game/layout";
import { displayLine, layoutSyllables, lineText, markerPosition } from "../game/lyrics";
import { FONT_STACK, type Palette } from "./theme";

interface Syllable {
  base: Text;
  hi: Text;
  /** Egen maske per stavelse, tildelt én gang (å bytte maske hver frame gir lekkasje av maskeobjektet). */
  mask: Graphics;
  x: number;
  width: number;
  /** Sist tegnede fremdrift (-1 = aldri tegnet). */
  drawn: number;
}

let measureCtx: CanvasRenderingContext2D | null = null;
/** Måler tekst med samme font som Pixi bruker (mellomrom blir riktig, i motsetning til Pixi sin trimming). */
function measure(font: string, s: string): number {
  measureCtx ??= document.createElement("canvas").getContext("2d")!;
  measureCtx.font = font;
  return measureCtx.measureText(s).width;
}

export class LyricsView {
  readonly root = new Container();
  private readonly dots = new Graphics();
  private readonly cur = new Container();
  private readonly next: Text;

  private lines: readonly LineView[] = [];
  private rect: Rect = { x: 0, y: 0, w: 100, h: 100 };
  private accents: number[] = [];
  private shownIndex = -2;
  private syllables: Syllable[] = [];
  private fade = 1;
  private curSize = 40;
  private curHeight = 0;

  constructor(
    private readonly palette: Palette,
    private readonly blocks: number,
  ) {
    this.next = new Text({
      text: "",
      style: { fontFamily: FONT_STACK, fontSize: 24, fontWeight: "600", fill: palette.dim, stroke: { color: palette.bg, width: 4, join: "round" } },
    });
    this.next.anchor.set(0.5, 0);
    this.root.addChild(this.dots, this.cur, this.next);
  }

  /** `accents` er fargene til spillerne som synger denne stemmen. */
  setup(rect: Rect, lines: readonly LineView[], accents: number[]): void {
    this.rect = rect;
    this.lines = lines;
    this.accents = accents;
    this.curSize = Math.round(Math.max(22, Math.min(80, rect.h * (this.blocks === 2 ? 0.42 : 0.4))));
    this.next.style.fontSize = Math.round(this.curSize * 0.58);
    this.next.position.set(rect.x + rect.w / 2, rect.y + rect.h * 0.58);
    this.dots.clear();
    const r = Math.max(5, rect.h * 0.06);
    accents.forEach((c, i) => this.dots.circle(rect.x + r + i * (r * 2.6), rect.y + rect.h * 0.3, r).fill(c));
    this.shownIndex = -2;
  }

  private clearSyllables(): void {
    for (const s of this.syllables) {
      s.base.destroy();
      s.hi.destroy();
      s.mask.destroy();
    }
    this.syllables = [];
  }

  private build(index: number): void {
    this.clearSyllables();
    const line = this.lines[index];
    if (!line) return;
    const size = this.curSize;
    const font = `700 ${size}px ${FONT_STACK}`;
    const boxes = layoutSyllables(
      line.notes.map((n) => n.text),
      (s) => measure(font, s),
    );
    const total = boxes.reduce((m, b) => Math.max(m, b.x + b.width), 0);
    const sidePad = this.accents.length * this.rect.h * 0.16 + 24;
    const avail = this.rect.w - 2 * sidePad;
    const scale = total > avail ? avail / total : 1;
    this.cur.scale.set(scale);
    this.cur.position.set(this.rect.x + (this.rect.w - total * scale) / 2, this.rect.y + this.rect.h * 0.02);
    this.curHeight = size * 1.35;
    const mk = (text: string, fill: number): Text =>
      new Text({
        text,
        style: { fontFamily: FONT_STACK, fontSize: size, fontWeight: "700", fill, stroke: { color: this.palette.bg, width: Math.max(4, size * 0.12), join: "round" } },
      });
    this.syllables = boxes.map((b) => {
      const base = mk(b.text, this.palette.text);
      const hi = mk(b.text, this.palette.gold);
      base.x = hi.x = b.x;
      hi.visible = false;
      const mask = new Graphics();
      hi.mask = mask;
      this.cur.addChild(base, hi, mask);
      return { base, hi, mask, x: b.x, width: b.width, drawn: -1 };
    });
  }

  update(now: number, dtMs: number): void {
    const disp = displayLine(this.lines, now);
    if (!disp) {
      this.cur.visible = false;
      this.next.visible = false;
      return;
    }
    this.cur.visible = true;
    if (disp.index !== this.shownIndex) {
      this.shownIndex = disp.index;
      this.build(disp.index);
      this.fade = 0;
      const nextLine = disp.nextIndex === null ? null : this.lines[disp.nextIndex];
      this.next.visible = !!nextLine;
      if (nextLine) {
        this.next.text = lineText(nextLine);
        this.next.scale.set(1);
        const maxW = this.rect.w - 48;
        if (this.next.width > maxW) this.next.scale.set(maxW / this.next.width);
      }
    }
    this.fade = Math.min(1, this.fade + dtMs / 180);
    this.cur.alpha = this.fade;
    this.next.alpha = 0.55 + 0.45 * this.fade;
    // «Kommende» linje er litt dempet til den starter.
    if (disp.phase === "upcoming") this.cur.alpha *= 0.8;

    const line = this.lines[disp.index]!;
    const m = markerPosition(line.notes, now);
    for (let i = 0; i < this.syllables.length; i++) {
      const s = this.syllables[i]!;
      // Ferdige stavelser er helt uthevet, den som synges delvis, resten ikke.
      const p = i < m.index ? 1 : i === m.index ? m.progress : 0;
      s.hi.visible = p > 0;
      if (p === s.drawn) continue;
      s.drawn = p;
      const pad = 14;
      s.mask
        .clear()
        .rect(s.x - pad, -this.curHeight * 0.1, pad + (p >= 1 ? s.width + pad : s.width * p), this.curHeight * 1.4)
        .fill(0xffffff);
    }
  }

  destroy(): void {
    this.root.destroy({ children: true });
  }
}
