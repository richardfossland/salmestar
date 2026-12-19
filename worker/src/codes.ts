import { ROOM_CODE_ALPHABET, ROOM_CODE_LEN } from "@salmestar/protocol";

/** Romkode av ROOM_CODE_ALPHABET. Avvisningsprøving gir jevn fordeling uten skjevhet. */
export function randomRoomCode(): string {
  const n = ROOM_CODE_ALPHABET.length;
  const limit = 256 - (256 % n);
  let out = "";
  while (out.length < ROOM_CODE_LEN) {
    const bytes = crypto.getRandomValues(new Uint8Array(ROOM_CODE_LEN * 2));
    for (const b of bytes) {
      if (b < limit && out.length < ROOM_CODE_LEN) out += ROOM_CODE_ALPHABET[b % n];
    }
  }
  return out;
}

export function isValidRoomCode(code: string): boolean {
  if (code.length !== ROOM_CODE_LEN) return false;
  for (const c of code) if (!ROOM_CODE_ALPHABET.includes(c)) return false;
  return true;
}

export function randomToken(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(32));
  let s = "";
  for (const b of bytes) s += b.toString(16).padStart(2, "0");
  return s;
}

export function randomConnId(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(6));
  let s = "";
  for (const b of bytes) s += b.toString(16).padStart(2, "0");
  return s;
}

/** Sammenligning som tar like lang tid uansett hvor tokenene er ulike. */
export function tokensEqual(a: string, b: string): boolean {
  const enc = new TextEncoder();
  const x = enc.encode(a);
  const y = enc.encode(b);
  let diff = x.length ^ y.length;
  const len = Math.max(x.length, y.length);
  for (let i = 0; i < len; i++) diff |= (x[i] ?? 0) ^ (y[i] ?? 0);
  return diff === 0;
}
