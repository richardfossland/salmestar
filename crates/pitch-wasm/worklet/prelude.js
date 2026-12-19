// AudioWorkletGlobalScope har ikke TextDecoder/TextEncoder. API-et vårt sender aldri strenger,
// men wasm-bindgen-glue lager objektene ved innlasting, så vi gir dem enkle stand-ins.
if (typeof TextDecoder === "undefined") {
  globalThis.TextDecoder = class {
    decode() {
      return "";
    }
  };
}
if (typeof TextEncoder === "undefined") {
  globalThis.TextEncoder = class {
    encode() {
      return new Uint8Array(0);
    }
    encodeInto() {
      return { read: 0, written: 0 };
    }
  };
}
