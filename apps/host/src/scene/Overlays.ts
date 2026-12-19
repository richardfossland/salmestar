// Topplinje (tittel, artist, fremdrift) og de to hele-skjerm-tilstandene: venter og resultat.
import { Container, Graphics, Text } from "pixi.js";
import type { PlayerResult } from "@salmestar/protocol";
import type { PlayerState } from "../game/state";
import type { Rect } from "../game/layout";
import { uiText } from "../uiText";
import { FONT_STACK, parseColor, type Palette } from "./theme";

const txt = (size: number, fill: number, weight: "400" | "600" | "700" | "800" = "700"): Text =>
  new Text({ text: "", style: { fontFamily: FONT_STACK, fontSize: size, fontWeight: weight, fill } });

export class HeaderView {
  readonly root = new Container();
  private readonly title: Text;
  private readonly artist: Text;
  private readonly bar = new Graphics();
  private rect: Rect = { x: 0, y: 0, w: 100, h: 40 };
  private durationMs = 1;

  constructor(private readonly palette: Palette) {
    this.title = txt(32, palette.gold, "800");
    this.artist = txt(22, palette.dim, "600");
    this.root.addChild(this.bar, this.title, this.artist);
  }

  setup(rect: Rect, title: string, artist: string, durationMs: number): void {
    this.rect = rect;
    this.durationMs = Math.max(1, durationMs);
    this.title.style.fontSize = Math.round(Math.max(18, rect.h * 0.55));
    this.artist.style.fontSize = Math.round(Math.max(13, rect.h * 0.34));
    this.title.text = title;
    this.artist.text = artist;
    this.title.position.set(rect.x, rect.y);
    this.artist.position.set(rect.x + this.title.width + 16, rect.y + rect.h * 0.22);
  }

  update(songMs: number): void {
    const { x, y, w, h } = this.rect;
    const k = Math.max(0, Math.min(1, songMs / this.durationMs));
    this.bar.clear();
    this.bar.roundRect(x, y + h - 4, w, 4, 2).fill({ color: 0xffffff, alpha: 0.1 });
    if (k > 0) this.bar.roundRect(x, y + h - 4, Math.max(4, w * k), 4, 2).fill({ color: this.palette.gold, alpha: 0.9 });
  }
}

/** Før noen sang er lastet. */
export class IdleView {
  readonly root = new Container();
  private readonly title: Text;
  private readonly sub: Text;

  constructor(palette: Palette) {
    this.title = txt(96, palette.gold, "800");
    this.sub = txt(30, palette.dim, "600");
    this.title.text = uiText.venterTittel;
    this.sub.text = uiText.venterTekst;
    this.title.anchor.set(0.5);
    this.sub.anchor.set(0.5);
    this.root.addChild(this.title, this.sub);
  }

  resize(w: number, h: number): void {
    const s = Math.min(w / 1280, h / 720);
    this.title.style.fontSize = Math.round(96 * s);
    this.sub.style.fontSize = Math.round(30 * s);
    this.title.position.set(w / 2, h * 0.42);
    this.sub.position.set(w / 2, h * 0.42 + 90 * s);
  }
}

/** Poengtavle når sangen er ferdig. Tegnes på nytt bare når resultatene endres. */
export class ResultsView {
  readonly root = new Container();
  private readonly dim = new Graphics();
  private readonly body = new Container();
  private w = 1;
  private h = 1;
  private shown: PlayerResult[] | null = null;
  private players: PlayerState[] = [];

  constructor(private readonly palette: Palette) {
    this.root.addChild(this.dim, this.body);
    this.root.visible = false;
  }

  resize(w: number, h: number): void {
    this.w = w;
    this.h = h;
    this.dim.clear().rect(0, 0, w, h).fill({ color: this.palette.bg, alpha: 0.78 });
    if (this.shown) this.build(this.shown);
  }

  show(results: PlayerResult[] | null, players: PlayerState[]): void {
    this.players = players;
    this.root.visible = !!results;
    if (results === this.shown) return;
    this.shown = results;
    if (results) this.build(results);
  }

  private build(results: PlayerResult[]): void {
    for (const c of this.body.removeChildren()) c.destroy({ children: true });
    const s = Math.min(this.w / 1280, this.h / 720);
    const head = txt(Math.round(64 * s), this.palette.gold, "800");
    head.text = uiText.resultat;
    head.anchor.set(0.5, 0);
    head.position.set(this.w / 2, this.h * 0.12);
    this.body.addChild(head);

    const sorted = [...results].sort((a, b) => b.score - a.score);
    const rowH = Math.round(84 * s);
    const top = this.h * 0.12 + 100 * s;
    const colW = Math.min(this.w * 0.8, 1000 * s);
    const x0 = (this.w - colW) / 2;
    sorted.forEach((r, i) => {
      const p = this.players.find((q) => q.player.id === r.playerId);
      const y = top + i * rowH;
      const color = parseColor(p?.player.color ?? "") ?? this.palette.blue;
      const row = new Graphics();
      row.roundRect(x0, y, colW, rowH - 10 * s, 14).fill({ color: this.palette.panel, alpha: 0.9 });
      row.roundRect(x0, y, 8 * s, rowH - 10 * s, 4).fill(color);
      this.body.addChild(row);
      const place = txt(Math.round(40 * s), i === 0 ? this.palette.gold : this.palette.dim, "800");
      place.text = `${i + 1}.`;
      place.position.set(x0 + 28 * s, y + 12 * s);
      const name = txt(Math.round(34 * s), this.palette.text);
      name.text = p?.player.name ?? r.playerId;
      name.position.set(x0 + 100 * s, y + 6 * s);
      const title = txt(Math.round(22 * s), this.palette.dim, "600");
      title.text = r.title;
      title.position.set(x0 + 100 * s, y + 6 * s + 38 * s);
      const score = txt(Math.round(44 * s), this.palette.gold, "800");
      score.text = Math.round(r.score).toString().replace(/\B(?=(\d{3})+(?!\d))/g, " ");
      score.anchor.set(1, 0);
      score.position.set(x0 + colW - 28 * s, y + 8 * s);
      this.body.addChild(place, name, title, score);
    });
  }
}
