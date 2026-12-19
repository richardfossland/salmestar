// Én spillers felt: spillerkort til venstre og rullende notebane til høyre.
import { Container, Graphics, Text } from "pixi.js";
import type { LineRating, LineView } from "@salmestar/protocol";
import type { LaneLayout } from "../game/layout";
import type { PlayerState } from "../game/state";
import {
  midiToY,
  noteHeight,
  nowX,
  overlap,
  rowCount,
  timeToX,
  trackPitchRange,
  visibleNotes,
  visibleRange,
  type PitchRange,
  type Viewport,
} from "../game/timeline";
import { FONT_STACK, mix, parseColor, type Palette, type SceneTheme } from "./theme";

/** Hvor mange ms notebanen viser, og hvor «nå»-streken står. */
export const WINDOW_MS = 5000;
export const NOW_FRAC = 0.2;

const RATING_LABEL: Record<LineRating, string> = {
  poor: "Svakt",
  ok: "Greit",
  good: "Bra",
  great: "Flott",
  perfect: "Perfekt!",
};
const POPUP_MS = 1600;

const spaced = (n: number): string => Math.round(n).toString().replace(/\B(?=(\d{3})+(?!\d))/g, " ");

function fitText(t: Text, maxWidth: number): void {
  t.scale.set(1);
  if (t.width > maxWidth && maxWidth > 0) t.scale.set(maxWidth / t.width);
}

export class LaneView {
  readonly root = new Container();
  private readonly panel = new Graphics();
  private readonly grid = new Graphics();
  private readonly clip = new Container();
  private readonly clipMask = new Graphics();
  private readonly notes = new Graphics();
  private readonly trail = new Graphics();
  private readonly nowLine = new Graphics();
  private readonly card = new Graphics();
  private readonly nameText: Text;
  private readonly scoreText: Text;
  private readonly comboText: Text;
  private readonly avatarText: Text;
  private readonly popupText: Text;

  private ps!: PlayerState;
  private lines: readonly LineView[] = [];
  private range: PitchRange = { min: 55, max: 66 };
  private layout!: LaneLayout;
  private vp!: Viewport;
  private color = 0xffffff;
  private noteH = 16;

  private shownScore = 0;
  private lastScoreInt = -1;
  private lastCombo = 0;
  private comboPulse = 0;
  private popupKey = "";

  constructor(
    private readonly theme: SceneTheme,
    private readonly palette: Palette,
  ) {
    const text = (size: number, fill: number, weight: "400" | "700" | "800" = "700"): Text =>
      new Text({ text: "", style: { fontFamily: FONT_STACK, fontSize: size, fontWeight: weight, fill } });
    this.nameText = text(24, palette.text);
    this.scoreText = text(40, palette.gold, "800");
    this.comboText = text(20, palette.gold);
    this.avatarText = text(30, 0xffffff, "800");
    this.popupText = text(30, palette.gold, "800");
    this.popupText.style.stroke = { color: palette.bg, width: 5, join: "round" };
    this.popupText.anchor.set(0, 0);

    this.clip.mask = this.clipMask;
    this.clip.addChild(this.notes, this.trail);
    this.root.addChild(this.panel, this.grid, this.clipMask, this.clip, this.nowLine, this.popupText, this.card);
    this.root.addChild(this.nameText, this.scoreText, this.comboText, this.avatarText);
  }

  /** Kobler banen til en spiller og en stemme. Kalles ved ny sang og ved endret størrelse. */
  setup(layout: LaneLayout, ps: PlayerState, lines: readonly LineView[]): void {
    this.layout = layout;
    this.ps = ps;
    this.lines = lines;
    this.color = parseColor(ps.player.color) ?? this.palette.blue;
    this.range = trackPitchRange(lines);
    const hw = layout.highway;
    this.vp = { x: hw.x, width: hw.w, nowFrac: NOW_FRAC, windowMs: WINDOW_MS };
    this.noteH = noteHeight(this.range, hw.h);
    this.shownScore = ps.score;
    this.lastScoreInt = -1;
    this.lastCombo = ps.combo;
    this.drawStatic();
    this.layoutCard();
  }

  private drawStatic(): void {
    const { highway: hw } = this.layout;
    const p = this.palette;
    this.panel.clear();
    this.panel.roundRect(hw.x, hw.y, hw.w, hw.h, 14).fill({ color: p.panel, alpha: 0.72 });
    this.panel.roundRect(hw.x, hw.y, hw.w, hw.h, 14).stroke({ width: 2, color: this.color, alpha: 0.55 });

    this.clipMask.clear().roundRect(hw.x, hw.y, hw.w, hw.h, 14).fill(0xffffff);

    // Tonerader: svake linjer per halvtone, kraftigere ved hver C.
    this.grid.clear();
    const rows = rowCount(this.range);
    const rh = hw.h / rows;
    for (let i = 0; i <= rows; i++) {
      const y = hw.y + i * rh;
      this.grid.moveTo(hw.x + 8, y).lineTo(hw.x + hw.w - 8, y);
    }
    this.grid.stroke({ width: 1, color: 0xffffff, alpha: 0.045 });
    for (let m = this.range.min; m <= this.range.max; m++) {
      if (m % 12 !== 0) continue;
      const y = midiToY(m, this.range, hw.y, hw.h);
      this.grid.moveTo(hw.x + 8, y).lineTo(hw.x + hw.w - 8, y);
    }
    this.grid.stroke({ width: 1.5, color: p.gold, alpha: 0.18 });

    // «Nå»-streken.
    const nx = nowX(this.vp);
    this.nowLine.clear();
    this.nowLine.rect(nx - 6, hw.y + 4, 12, hw.h - 8).fill({ color: p.gold, alpha: 0.1 });
    this.nowLine.moveTo(nx, hw.y + 4).lineTo(nx, hw.y + hw.h - 4).stroke({ width: 2.5, color: mix(p.gold, 0xffffff, 0.3), alpha: 0.85 });
  }

  private layoutCard(): void {
    const { card } = this.layout;
    const p = this.palette;
    const ch = card.h;
    const pad = Math.round(ch * 0.09);
    const stripe = 6;
    const d = Math.min(ch * 0.62, card.w * 0.34);
    const cx = card.x + stripe + pad + d / 2;
    const cy = card.y + ch / 2;

    this.card.clear();
    this.card.roundRect(card.x, card.y, card.w, ch, 14).fill({ color: p.panel, alpha: 0.82 });
    this.card.roundRect(card.x, card.y, stripe, ch, 3).fill(this.color);
    this.card.roundRect(card.x, card.y, card.w, ch, 14).stroke({ width: 2, color: this.color, alpha: 0.55 });
    // Avatarplass: en farget sirkel med initial. `player.avatar` (f.eks. «orgel») tegnes i bølge 2.
    this.card.circle(cx, cy, d / 2).fill({ color: this.color, alpha: 0.95 });
    this.card.circle(cx, cy, d / 2).stroke({ width: 3, color: mix(this.color, 0xffffff, 0.6), alpha: 0.9 });

    const tx = cx + d / 2 + pad;
    const avail = card.x + card.w - pad - tx;

    this.avatarText.style.fontSize = Math.round(d * 0.5);
    this.avatarText.text = ([...this.ps.player.name][0] ?? "?").toUpperCase();
    this.avatarText.anchor.set(0.5);
    this.avatarText.position.set(cx, cy);

    this.nameText.style.fontSize = Math.round(Math.max(16, Math.min(32, ch * 0.17)));
    this.nameText.text = this.ps.player.name;
    this.nameText.position.set(tx, card.y + ch * 0.12);
    fitText(this.nameText, avail);

    this.scoreText.style.fontSize = Math.round(Math.max(24, Math.min(64, ch * 0.3)));
    this.scoreText.position.set(tx, card.y + ch * 0.36);
    this.scoreText.text = spaced(this.shownScore);
    fitText(this.scoreText, avail);

    this.comboText.style.fontSize = Math.round(Math.max(14, Math.min(26, ch * 0.13)));
    this.comboText.position.set(tx, card.y + ch * 0.74);
  }

  update(now: number, dtMs: number): void {
    const ps = this.ps;
    const { highway: hw, card } = this.layout;
    const style = this.theme.noteStyle;
    const range = this.range;

    // --- Notebane ---
    const [from, to] = visibleRange(now, this.vp);
    const g = this.notes;
    g.clear();
    for (const n of visibleNotes(this.lines, from, to)) {
      const x = timeToX(n.startMs, now, this.vp);
      const w = Math.max(3, timeToX(n.endMs, now, this.vp) - x);
      const y = midiToY(n.midi, range, hw.y, hw.h) - this.noteH / 2;
      const d = {
        g,
        x,
        y,
        w,
        h: this.noteH,
        kind: n.kind,
        color: this.color,
        active: now >= n.startMs && now < n.endMs,
        palette: this.palette,
      };
      style.drawNote(d);
      if (n.kind === "freestyle") continue;
      for (const span of ps.hits) {
        if (span.end < n.startMs) continue;
        if (span.start > n.endMs) break;
        const o = overlap(span.start, span.end, n.startMs, n.endMs);
        if (!o) continue;
        const hx = timeToX(o[0], now, this.vp);
        const hwid = Math.max(2, timeToX(o[1], now, this.vp) - hx);
        style.drawHit({ ...d, x: hx, w: hwid });
      }
    }

    this.drawTrail(now, from);

    // --- Spillerkort ---
    const target = ps.score;
    this.shownScore += (target - this.shownScore) * Math.min(1, dtMs / 120);
    if (Math.abs(target - this.shownScore) < 0.5) this.shownScore = target;
    const si = Math.round(this.shownScore);
    if (si !== this.lastScoreInt) {
      this.lastScoreInt = si;
      this.scoreText.text = spaced(si);
      fitText(this.scoreText, card.x + card.w - this.scoreText.x - card.h * 0.09);
    }
    if (ps.combo !== this.lastCombo) {
      if (ps.combo > this.lastCombo) this.comboPulse = 1;
      this.lastCombo = ps.combo;
    }
    this.comboPulse = Math.max(0, this.comboPulse - dtMs / 350);
    const showCombo = ps.combo >= 2;
    this.comboText.visible = showCombo;
    if (showCombo) {
      this.comboText.text = `Kombo ×${ps.combo}`;
      this.comboText.scale.set(1 + 0.25 * this.comboPulse);
    }
    this.root.alpha = ps.player.connected ? 1 : 0.4;

    this.updatePopup(now);
  }

  private drawTrail(now: number, from: number): void {
    const g = this.trail;
    g.clear();
    const trail = this.ps.trail;
    if (trail.length === 0) return;
    const hw = this.layout.highway;
    const yOf = (midi: number): number => Math.max(hw.y + 4, Math.min(hw.y + hw.h - 4, midiToY(midi, this.range, hw.y, hw.h)));
    const miss: number[] = [];
    const hit: number[] = [];
    let prev: (typeof trail)[number] | null = null;
    for (const pt of trail) {
      if (pt.t < from - 100) {
        prev = pt;
        continue;
      }
      if (prev && pt.midi !== null && prev.midi !== null && pt.t - prev.t <= 90) {
        const arr = pt.hit ? hit : miss;
        arr.push(timeToX(prev.t, now, this.vp), yOf(prev.midi), timeToX(pt.t, now, this.vp), yOf(pt.midi));
      }
      prev = pt;
    }
    const stroke = (pts: number[], width: number, color: number, alpha: number): void => {
      if (pts.length === 0) return;
      for (let i = 0; i < pts.length; i += 4) g.moveTo(pts[i]!, pts[i + 1]!).lineTo(pts[i + 2]!, pts[i + 3]!);
      g.stroke({ width, color, alpha, cap: "round", join: "round" });
    };
    stroke(miss, 4, this.color, 0.55);
    stroke(hit, 9, mix(this.color, 0xffffff, 0.2), 0.3);
    stroke(hit, 5, mix(this.color, 0xffffff, 0.75), 0.95);

    // Markør i enden av kurven: «her synger du nå».
    const last = trail[trail.length - 1]!;
    if (last.midi !== null && now - last.t < 160) {
      const x = timeToX(last.t, now, this.vp);
      const y = yOf(last.midi);
      g.circle(x, y, 11).fill({ color: this.color, alpha: 0.35 });
      g.circle(x, y, 6.5).fill({ color: last.hit ? 0xffffff : mix(this.color, 0xffffff, 0.35) });
    }
  }

  private updatePopup(now: number): void {
    const pop = this.ps.popup;
    const t = this.popupText;
    if (!pop) {
      t.visible = false;
      return;
    }
    const age = now - pop.atMs;
    if (age < 0 || age > POPUP_MS) {
      t.visible = false;
      return;
    }
    const key = `${pop.lineIndex}:${pop.rating}:${pop.atMs}`;
    if (key !== this.popupKey) {
      this.popupKey = key;
      t.text = RATING_LABEL[pop.rating];
      t.style.fill = pop.rating === "poor" ? this.palette.dim : pop.rating === "perfect" ? 0xffffff : pop.rating === "ok" ? this.palette.text : this.palette.gold;
      t.style.fontSize = Math.round(Math.max(18, Math.min(40, this.layout.highway.h * 0.2)));
    }
    const k = age / POPUP_MS;
    t.visible = true;
    t.alpha = k < 0.7 ? 1 : 1 - (k - 0.7) / 0.3;
    t.x = nowX(this.vp) + 22;
    t.y = this.layout.highway.y + 6 - 14 * k;
  }

  destroy(): void {
    this.root.destroy({ children: true });
  }
}
