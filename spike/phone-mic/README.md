# Fase 0: mobilmikrofon over lokalt nett

Mål: finne ut hvilken transport som virker for mobilmikrofon på **iPhone (Safari)** og **Android (Chrome)** uten internett. Største risiko er at Safari avviser `wss://` mot selvsignert sertifikat selv etter at du har godtatt varselet.

Dette er en frittstående testserver. Ingenting her er en del av selve spillet, og ingenting går ut på internett. Det sendes ikke lyd, bare tone og volum (`PitchFrame`, samme form som i `crates/salmestar-protocol`).

## Hva som testes

| | Transport | Sertifikat | Venter vi |
| --- | --- | --- | --- |
| (a) | `wss://` WebSocket | selvsignert | Feiler på iPhone, virker på Android |
| (b) | `fetch`-POST opp og Server-Sent Events ned | selvsignert | Virker på begge (siden er allerede godtatt over https) |
| (c) | (a) eller (b) | ekte sertifikat for et underdomene av sundaysuite.app | Virker overalt, krever DNS-oppsett |
| (d) | Kablede mikrofoner | – | Reserve, trenger ingen test her |

Siden velger mellom (a) og (b) med to knapper. Test (c) ved å starte serveren på nytt med et ekte sertifikat (se nederst) og kjøre de samme to transportene.

## 1. Start serveren (på Macen/PC-en)

Du trenger Rust (`cargo`). Fra denne mappen:

```bash
cargo run --release
```

Første gang lages et selvsignert sertifikat for maskinens wifi-adresse i `~/.salmestar/spike-certs/` (utenfor repoet, nøkkelen får rettigheter 0600; bytt mappe med `--cert-dir`). Det gjenbrukes til IP-en endrer seg. Terminalen viser:

- hjelpesiden `http://<ip>:7080` og en **QR-kode** til den
- testsiden `https://<ip>:7443`
- `http://localhost:7080/test`: testsiden over vanlig http, bare fra denne maskinen (localhost regnes som sikker, så mikrofonen virker uten sertifikatvarsel)

Valg:

| Flagg | Betydning |
| --- | --- |
| `--ip 192.168.8.2` | Bruk denne adressen, hvis programmet velger feil nettverkskort |
| `--regenerate` | Lag nytt sertifikat |
| `--cert-dir mappe` | Hvor det selvsignerte sertifikatet og nøkkelen lagres (standard `~/.salmestar/spike-certs`) |
| `--quiet` | Én sammendragslinje i sekundet i stedet for én linje per pakke |
| `--cert fil.pem --key nokkel.pem --host navn.sundaysuite.app` | Ekte sertifikat, transport (c) |

Hold terminalen synlig mens du tester. Den skriver én linje per pakke og alle feil siden rapporterer.

**Brannmur:** macOS spør «Vil du tillate innkommende tilkoblinger?» første gang. Svar *Tillat*. Hvis ikke når ikke telefonen frem.

## 2. Test på en mobil (gjør dette per enhet og per nett)

Før du starter: mobil og PC på samme nett, **mobildata og VPN av**, og skjermen på mobilen skal ikke låse seg under testen.

1. Skann QR-koden i terminalen med kameraet. Hjelpesiden åpnes. *Det er første nettverkstest:* ser du ikke hjelpesiden, skriv «ser ikke verten» i tabellen (typisk klientisolasjon på nettet). Prøv da å taste adressen for hånd.
2. Trykk **Åpne mikrofontesten**. Nettleseren viser et sertifikatvarsel. Godta det:
   - iPhone: *Vis detaljer* → *besøk dette nettstedet* → *Besøk nettsted*
   - Android: *Avansert* → *Fortsett til … (utrygt)*
3. Velg **(a) wss://**, lydkilde **Mikrofon**, trykk **Start**. Si ja til mikrofon.
4. Nynn eller syng en tone. Siden skal vise tonenavn («A4 +12 cent»), volumstolpe og status **sender**.
5. La det gå i ca. 20 sekunder. Skriv av tallene under (se «Hva du leser av»).
6. Trykk **Stopp**, velg **(b) fetch + SSE**, trykk **Start**, og gjenta fra 4.
7. Hvis en transport feiler, står det en rød forklaring på siden, og den samme feilen skrives i terminalen på verten. Ta bilde av siden. Trykk **Kopier** for å kopiere hele loggen.

Prøv også: bytt app og kom tilbake (iPhone pauser ofte lyd i bakgrunnen), og snu telefonen, så vi ser om forbindelsen overlever.

Skulle mikrofonen ikke virke, men du vil teste transporten: velg lydkilde **Syntetisk tone**. Den sender falske tonepakker uten mikrofon.

### Hva du leser av

| På siden | Betydning | Vi vil ha |
| --- | --- | --- |
| Rundtur ping/pong | Tur-retur mobil → vert → mobil | under ca. 30 ms på reiserouter |
| Klokkeforskjell | Mobilens klokke mot vertens (brukes til å tidsstemple frames) | bare til info |
| Enveis, nyeste frame | Fra tonen ble målt til verten fikk den | under ca. 50 ms |
| Enveis, snitt og maks | Som over, men over alle frames. Inkluderer opptil 100 ms pakkering (5 frames per pakke) | snitt under ca. 80 ms |
| Rundtur per pakke | Send pakke til kvittering | gir grov kontroll på enveistallet |

Enveistallene bruker klokkesynken, så de har en feilmargin på omtrent halve rundturen. Hvis «Enveis» blir negativ eller helt feil, skriv det i merknaden: da stemmer ikke synken (asymmetrisk nett).

Tonehøyden regnes på mobilen (pitchy i en AudioWorklet, vindu 2048 samples, ny måling ca. hvert 21. ms), og ekko-demping, støyfjerning og autoforsterkning er slått av.

### Terskler: disse må mobilklienten i bølge 2 bruke

Testsiden bruker de samme portene som Encores `PitchDetector` (`crates/encore-core/src/pitch/mod.rs`). Under dem sendes `midi: null`:

| Port | Verdi |
| --- | --- |
| Klarhet (McLeod) | ≥ 0,48 |
| Frekvens | 75–950 Hz |
| RMS over hele vinduet (regnes selv) | ≥ 0,0055 |

RMS må regnes selv: pitchys `minVolumeDecibels` regner `10^(dB/10)` i stedet for `10^(dB/20)` og virker derfor i praksis ikke. Portene ligger øverst i `worklet-src/pitch-worklet.src.js`.

## 3. Utfyllingstabell

Skriv *virker* / *virker ikke* / *ustabil*, deretter enveis snitt i ms og en merknad (feilmelding, hva som skjedde). Én rad per enhet. Kopier tabellen og send den til koordinatoren.

| Enhet (modell, iOS/Android-versjon, nettleser) | Nett | (a) wss | (b) POST+SSE | (c) ekte sertifikat | Merknad |
| --- | --- | --- | --- | --- | --- |
| iPhone … | Reiserouter | | | | |
| iPhone … | Skolens nett | | | | |
| iPhone … | Kirkens nett | | | | |
| Android … | Reiserouter | | | | |
| Android … | Skolens nett | | | | |
| Android … | Kirkens nett | | | | |

Format i cellene: `virker / 42 ms / merknad`. Eksempel: `virker ikke / – / «wss kom aldri opp (kode 1006)»`.

Test minst to ulike iPhone-er hvis du kan (en med nyeste iOS og en eldre), og både Safari og Chrome på iPhone (Chrome på iOS bruker samme motor som Safari, men er greit å krysssjekke).

**Skole- og kirkenett:** Hvis hjelpesiden ikke åpnes, er det nesten alltid klientisolasjon (nettet lar ikke enheter snakke med hverandre) eller at PC-en står på kablet nett i et annet delnett. Det er et funn, ikke en feil. Skriv det i tabellen. Anbefalt oppsett er uansett en egen reiserouter.

## 4. Test på samme maskin (uten telefon)

Dette er det som er testet av utvikleren. Åpne `http://localhost:7080/test` i Chrome, velg transport, og start. Både mikrofon og «Syntetisk tone» virker. Her brukes `ws://` uten TLS, siden sertifikatet ellers ville gitt varsel. TLS-laget (`wss://` og POST/SSE mot port 7443) er testet separat med `curl -k` og en WebSocket-klient som godtar sertifikatet.

## 5. Transport (c): ekte sertifikat for sundaysuite.app

Idé: telefonen går til `https://salme.sundaysuite.app:7443`. Navnet peker til PC-ens adresse på det lokale nettet, og sertifikatet er et vanlig Let's Encrypt-sertifikat. Da stoler alle nettlesere på det uten varsel, og `wss://` skal virke også på iPhone. Selve spillet trenger ikke internett. Bare utstedelsen av sertifikatet gjør det.

### 5.1 Få sertifikatet (DNS-01, krever internett én gang)

DNS-01 betyr at Let's Encrypt sjekker en TXT-oppføring i DNS, så PC-en trenger ikke være nådd utenfra. Velg et underdomene, her `salme.sundaysuite.app`.

Eksempel med [lego](https://go-acme.github.io/lego/) og Cloudflare som DNS-leverandør (bytt `cloudflare` og variabelen etter leverandør, [listen finnes her](https://go-acme.github.io/lego/dns/)):

```bash
brew install lego
export CLOUDFLARE_DNS_API_TOKEN=…   # token med «Edit zone DNS» for sundaysuite.app
lego --path ~/.salmestar/lego --email deg@example.no --dns cloudflare --domains salme.sundaysuite.app run
```

**Bruk alltid `--path` utenfor repoet.** Mappen inneholder privatnøkkelen til sertifikatet og ACME-kontonøkkelen, og repoet er offentlig. (`.gitignore` stopper `*.key`, `*.pem`, `*.crt` og `.lego/` som siste sikring, men ikke stol på den alene.)

Filene havner i `~/.salmestar/lego/certificates/`: `salme.sundaysuite.app.crt` (hele kjeden) og `salme.sundaysuite.app.key`. Sertifikatet varer 90 dager.

(`acme.sh --issue --dns dns_cf -d salme.sundaysuite.app` og `certbot` med DNS-plugin gjør det samme.)

### 5.2 La navnet peke til PC-en, lokalt

På reiseruteren (de fleste kjører dnsmasq/OpenWrt, f.eks. GL.iNet): legg inn en lokal DNS-oppføring som peker `salme.sundaysuite.app` til PC-ens faste adresse.

1. Gi PC-en fast adresse: DHCP-reservasjon på MAC-adressen, f.eks. `192.168.8.100`.
2. Legg inn navnet:
   - OpenWrt/LuCI: *Network → DHCP and DNS → Hostnames* (eller *Addresses* under *General settings*: `/salme.sundaysuite.app/192.168.8.100`).
   - Rent dnsmasq: `address=/salme.sundaysuite.app/192.168.8.100`
3. Hvis ruteren har «DNS rebind protection», må `sundaysuite.app` unntas (`rebind-domain-ok=/sundaysuite.app/`), ellers kaster den svaret fordi det er en privat adresse. Lokale `address=`-oppføringer rammes vanligvis ikke.

Kontroll fra mobil på nettet: åpne `https://salme.sundaysuite.app:7443` etter at serveren går. Fra PC: `dig salme.sundaysuite.app` skal gi `192.168.8.100`.

Enklere førstetest uten ruteroppsett: lag en vanlig A-oppføring `salme.sundaysuite.app → <PC-ens adresse>` hos DNS-leverandøren. Det virker bare på det nettet og hvis nettet ikke blokkerer private svar. Det holder til å se om iPhone godtar `wss://` med ekte sertifikat.

Ting som kan stjele navneoppslaget: mobilens «privat DNS»/DoH (Android) og iCloud Privat reléovergang (iPhone). Slå dem av under testen.

### 5.3 Start serveren med sertifikatet

```bash
cargo run --release -- \
  --cert ~/.salmestar/lego/certificates/salme.sundaysuite.app.crt \
  --key ~/.salmestar/lego/certificates/salme.sundaysuite.app.key \
  --host salme.sundaysuite.app
```

QR-koden og lenkene bruker da navnet. Kjør deretter punkt 2 for både (a) og (b), og fyll ut kolonnen «(c)».

### 5.4 Åpne spørsmål for (c), hvis den viser seg å virke

- Privatnøkkelen til sertifikatet må ligge på alle verts-PC-er. Er den med i selve appen, kan Let's Encrypt tilbakekalle sertifikatet hvis nøkkelen offentliggjøres. Alternativ: hver vert henter eget sertifikat (krever internett første gang), eller vi lager et eget lokalt sertifikatutsteder-opplegg.
- Sertifikatet må fornyes hvert 90. dag. Appen kan ikke regne med internett.
- Skolenett uten mulighet til å endre DNS: navnet kan ikke peke til PC-en. Da faller vi tilbake til (b).

### 5.5 Mulig reserve hvis (a)–(c) alle feiler på iPhone

Egen lokal sertifikatutsteder (CA): verten lager en CA og signerer tjenersertifikatet med den, og brukeren installerer og stoler på CA-profilen på telefonen (Innstillinger → Generelt → Om → Sertifikatinnstillinger). Er **ikke** bygget; det krever steg i telefonens innstillinger, så det er siste utvei.

## Feilsøking

| Symptom | Sannsynlig årsak |
| --- | --- |
| Hjelpesiden åpnes ikke på mobilen | Ulikt nett, klientisolasjon, eller macOS-brannmuren |
| Hjelpesiden åpnes, men ikke testsiden | Port 7443 blokkert, eller sertifikatvarselet ble ikke godtatt |
| «Nettleseren gir ikke tilgang til mikrofon» | Adressen starter ikke med `https://` |
| (a) feiler med kode 1006 | Safari avviser selvsignert sertifikat for WebSocket, eller 7443 er blokkert |
| (b) feiler med HTTP 409 | SSE-strømmen falt ned (mobilen sov). Trykk Stopp og Start |
| Tonen hopper en oktav | Normalt for noen stemmer med pitchy. Oktavfri poengberegning tar det senere |

## For utvikleren

- `src/main.rs`: axum-ruter, begge transporter, ping/pong og forsinkelsesmåling. `src/cert.rs`: rcgen, valg av IP og QR.
- `static/`: `index.html` og `app.js` (testsiden), `help.html` (hjelpesiden), `pitch-worklet.js` (**ferdig bygget**, sjekket inn).
- Pitchy (MIT) og fft.js (MIT) er bundlet inn i `static/pitch-worklet.js` fra `worklet-src/`. Lisensteksten ligger i `static/LICENSES.txt`. Bygg på nytt med `cd worklet-src && npm install && npm run build`. Dette trengs bare hvis worklet-koden endres. Alt er innebygd i binæren, så den kjører uten filer ved siden av.
- Meldingsformene er `ClientMessage`/`ServerMessage` fra `crates/salmestar-protocol` (`ping`/`pong`/`frames`), med tre tillegg som bare gjelder testen: `hello` (enhetsinfo), `seq` i `frames` og `ack` (kvittering med forsinkelse).
- Klokkesynk: median av 10 ping/pong ved start og et nytt ping hvert 5. sekund (sist 10 gjelder). `t` i hver frame er mobilens tid pluss median-offset, trukket tilbake til vinduets midtpunkt (ca. 21 ms).
