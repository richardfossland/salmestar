# Tredjepartskode i SalmeStar

| Hva | Hvor i SalmeStar | Kilde | Lisens |
| --- | --- | --- | --- |
| Encore-kjernen (parser, tonehøyde, poeng) | `crates/encore-core/` | https://github.com/lagmoellertim/encore, commit i `crates/encore-core/UPSTREAM` | MIT, © 2026 Tim-Luca Lagmöller, se `crates/encore-core/LICENSE` |
| Symphonia-oppsett for dekoding (probing, spor, pakker → stereo f32) | `src-tauri/src/audio/decode.rs` | https://github.com/lagmoellertim/encore, `crates/encore-audio/src/decode.rs`, commit `8223b56` | MIT, © 2026 Tim-Luca Lagmöller |
| Arkitekturidéer for cpal-inngang og lydtråden (én strøm per enhet delt av flere kanaler, analyse utenfor callbacken, tellende allokator i test). Koden er skrevet på nytt. | `src-tauri/src/audio/input.rs`, `alloc_guard.rs` | `encore-audio/src/input.rs`, `input/capture.rs`, `tests/rt_alloc.rs` | MIT, © 2026 Tim-Luca Lagmöller |

Legg til en rad for hver fil eller modul som kopieres eller tilpasses fra andre prosjekter. GPL-kode skal ikke inn.
