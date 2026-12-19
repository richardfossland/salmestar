// Standardtema: mørk kirkeglass-bakgrunn og notebjelker som glassmaleri-segmenter.
// Bølge 2 (H) lager flere temaer (stjernehimmel, fjord, kirkeinteriør, lovsang) som implementerer SceneTheme.
import { Container, Graphics, Sprite, Texture } from "pixi.js";
import type { Graphics as G } from "pixi.js";
import { mix, type Background, type NoteDraw, type NoteStyle, type Palette, type SceneTheme } from "../theme";

/** Tegner en stiplet linje som en del av en åpen sti (kalles før `stroke`). */
function dashedLine(g: G, x1: number, y1: number, x2: number, y2: number, dash: number, gap: number): void {
  const len = Math.hypot(x2 - x1, y2 - y1);
  if (len === 0) return;
  const ux = (x2 - x1) / len;
  const uy = (y2 - y1) / len;
  for (let d = 0; d < len; d += dash + gap) {
    const e = Math.min(d + dash, len);
    g.moveTo(x1 + ux * d, y1 + uy * d).lineTo(x1 + ux * e, y1 + uy * e);
  }
}

const isGolden = (k: NoteDraw["kind"]): boolean => k === "golden" || k === "goldenRap";
const isRap = (k: NoteDraw["kind"]): boolean => k === "rap" || k === "goldenRap";

export const glassNoteStyle: NoteStyle = {
  drawNote({ g, x, y, w, h, kind, color, active, palette }) {
    const gold = isGolden(kind);
    const base = gold ? palette.gold : color;
    const r = isRap(kind) ? 2 : Math.min(h / 2.4, w / 2);

    if (kind === "freestyle") {
      // Frie noter gir ingen poeng: stiplet ramme, nesten gjennomsiktig.
      g.roundRect(x, y, w, h, r).fill({ color: base, alpha: 0.08 });
      dashedLine(g, x + r, y, x + w - r, y, 7, 5);
      dashedLine(g, x + r, y + h, x + w - r, y + h, 7, 5);
      g.moveTo(x, y + r).lineTo(x, y + h - r).moveTo(x + w, y + r).lineTo(x + w, y + h - r);
      g.stroke({ width: 2, color: mix(base, 0xffffff, 0.35), alpha: 0.8 });
      return;
    }

    if (gold) g.roundRect(x - 3, y - 3, w + 6, h + 6, r + 3).fill({ color: palette.gold, alpha: active ? 0.38 : 0.2 });
    else if (active) g.roundRect(x - 2, y - 2, w + 4, h + 4, r + 2).fill({ color: base, alpha: 0.25 });

    // Glassmaleri: blyramme, farget glass og en lys kant øverst.
    g.roundRect(x, y, w, h, r).fill({ color: base, alpha: gold ? 0.92 : 0.5 });
    g.roundRect(x, y, w, h, r).stroke({ width: 2.5, color: gold ? mix(palette.gold, 0xffffff, 0.6) : mix(base, palette.bg, 0.55), alpha: 0.95 });
    if (h > 12 && w > 8) {
      g.moveTo(x + r, y + 3.5).lineTo(x + w - r, y + 3.5).stroke({ width: 1.5, color: 0xffffff, alpha: gold ? 0.5 : 0.22 });
    }
    if (isRap(kind)) {
      // Rap: bare stemme teller, så vi tegner loddrette streker i stedet for tonehøyde.
      for (let tx = x + 8; tx < x + w - 4; tx += 10) g.moveTo(tx, y + 3).lineTo(tx, y + h - 3);
      g.stroke({ width: 1.5, color: 0xffffff, alpha: 0.28 });
    }
  },

  drawHit({ g, x, y, w, h, kind, color, palette }) {
    if (kind === "freestyle") return;
    const lit = isGolden(kind) ? mix(palette.gold, 0xffffff, 0.75) : mix(color, 0xffffff, 0.6);
    const r = isRap(kind) ? 2 : Math.min(h / 2.4, w / 2);
    g.roundRect(x - 2, y - 3, w + 4, h + 6, r + 2).fill({ color: lit, alpha: 0.22 });
    g.roundRect(x, y + 1, w, h - 2, Math.max(1, r - 1)).fill({ color: lit, alpha: 0.95 });
  },
};

/** Radial «glød» som tekstur, laget i et lerret (ingen eksterne filer). */
function glowTexture(size = 256): Texture {
  const c = document.createElement("canvas");
  c.width = c.height = size;
  const ctx = c.getContext("2d")!;
  const grad = ctx.createRadialGradient(size / 2, size / 2, 0, size / 2, size / 2, size / 2);
  grad.addColorStop(0, "rgba(255,255,255,1)");
  grad.addColorStop(1, "rgba(255,255,255,0)");
  ctx.fillStyle = grad;
  ctx.fillRect(0, 0, size, size);
  return Texture.from(c);
}

function gradientTexture(top: string, bottom: string): Texture {
  const c = document.createElement("canvas");
  c.width = 4;
  c.height = 256;
  const ctx = c.getContext("2d")!;
  const grad = ctx.createLinearGradient(0, 0, 0, 256);
  grad.addColorStop(0, top);
  grad.addColorStop(1, bottom);
  ctx.fillStyle = grad;
  ctx.fillRect(0, 0, 4, 256);
  return Texture.from(c);
}

const css = (n: number): string => `#${n.toString(16).padStart(6, "0")}`;

function createGlassBackground(p: Palette): Background {
  const container = new Container();
  const sky = new Sprite(gradientTexture(css(mix(p.bg, p.blue, 0.22)), css(mix(p.bg, 0x000000, 0.35))));
  container.addChild(sky);

  const glowTex = glowTexture();
  // Tre store, myke «lysbrønner» i kirkeglassfargene som sakte driver.
  const glows = [p.blue, p.ruby, p.emerald].map((color, i) => {
    const s = new Sprite(glowTex);
    s.anchor.set(0.5);
    s.tint = color;
    s.alpha = 0.3;
    container.addChild(s);
    return { s, phase: i * 2.1 };
  });

  // Støvkorn i lyset.
  const dust = new Graphics();
  container.addChild(dust);
  const specks = Array.from({ length: 46 }, (_, i) => ({
    x: ((i * 0.6180339) % 1),
    y: ((i * 0.7548776) % 1),
    r: 0.8 + ((i * 7) % 5) * 0.45,
    speed: 0.004 + ((i * 13) % 7) * 0.0015,
  }));

  let w = 1;
  let h = 1;
  let time = 0;
  return {
    container,
    resize(width, height) {
      w = width;
      h = height;
      sky.width = w;
      sky.height = h;
      for (const g of glows) g.s.width = g.s.height = Math.max(w, h) * 0.9;
    },
    update(_songMs, dtMs) {
      time += dtMs / 1000;
      glows.forEach((g, i) => {
        g.s.x = w * (0.2 + 0.3 * i + 0.08 * Math.sin(time * 0.15 + g.phase));
        g.s.y = h * (0.35 + 0.12 * Math.cos(time * 0.12 + g.phase));
      });
      dust.clear();
      for (const s of specks) {
        s.y -= s.speed * (dtMs / 1000);
        if (s.y < -0.02) s.y = 1.02;
        dust.circle(s.x * w + Math.sin(time * 0.4 + s.x * 20) * 6, s.y * h, s.r);
      }
      dust.fill({ color: mix(p.gold, 0xffffff, 0.4), alpha: 0.28 });
    },
    destroy() {
      container.destroy({ children: true });
    },
  };
}

export const kirkeglassTheme: SceneTheme = {
  id: "kirkeglass",
  createBackground: createGlassBackground,
  noteStyle: glassNoteStyle,
};
