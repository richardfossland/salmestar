Syntetiske testsanger for utvikling. Ingen ekte innspillinger eller beskyttet tekst her.

| Mappe | Innhold |
| --- | --- |
| `skala-test` | C-durskala opp og ned, 4 linjer, 120 BPM |
| `duett-test` | Duett med P1/P2, to stemmer som veksler og overlapper på slutten, 100 BPM |
| `blandet-test` | Gylne, frie og rap-noter (`*`, `F`, `R`, `G`) og BPM-skifte på beat 40 (120 → 90) |

Hver mappe har `song.txt`, `audio.wav` (sinus med overtoner, rap som støy) og `salmestar.json`.

Filene lages av `crates/salmestar-core/examples/make_test_songs.rs`, så ikke rediger dem for hånd:

```
cargo run -p salmestar-core --example make_test_songs
```

Lyden lages fra den innleste sangen, så den følger parserens timing også etter BPM-skiftet.
