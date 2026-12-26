<p align="center">
  <a href="../README.md">English</a> ·
  <b>Italiano</b>
</p>

<div align="center">

<img src="images/icon.png" width="128" height="128" alt="">

# µBattery

**Scopri quali app scaricano la batteria del Mac, e quanto.**

Un'app per la barra dei menu dei Mac con chip Apple, scritta in Rust. Legge i contatori di energia che macOS tiene già,
funziona senza permessi di amministratore e non va mai online. Claude Code, Codex e altre IA possono
[interrogarla](#chiedi-alla-tua-ia-mcp) con un server MCP in sola lettura.

[![CI](https://img.shields.io/github/actions/workflow/status/Veeenz/ubattery/ci.yml?branch=main&label=CI&labelColor=232326)](https://github.com/Veeenz/ubattery/actions/workflows/ci.yml)
[![Ultima versione](https://img.shields.io/github/v/release/Veeenz/ubattery?label=versione&labelColor=232326&color=15803d)](https://github.com/Veeenz/ubattery/releases/latest)
[![macOS 15 o successivo su chip Apple](https://img.shields.io/badge/macOS_15+-chip_Apple-3d3d44?labelColor=232326)](#installazione)
[![Licenza MIT](https://img.shields.io/badge/licenza-MIT-3d3d44?labelColor=232326)](../LICENSE)

[![Scarica per macOS](https://img.shields.io/badge/Scarica_per_macOS-15803d?style=for-the-badge&logo=apple&logoColor=white)](https://github.com/Veeenz/ubattery/releases/latest/download/uBattery.dmg)

Gratuita, a codice aperto e [scritta con l'IA](#scritta-con-lia).<br>
Apple non l'ha controllata, quindi la prima volta macOS la blocca: [ecco come aprirla](#installazione).

</div>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/it/window-dark.png">
  <img src="images/it/window-light.png" width="100%" alt="La finestra di µBattery: il Mac consuma 8,43 W adesso, la batteria è al 38% con 3 h 41 min di autonomia. Un grafico divide le ultime 24 ore tra app, schermo e altro hardware, e una tabella elenca ogni app con i watt, l'energia e la percentuale di carica che ha usato.">
</picture>

<p align="center"><sub>Disegnata dal codice dell'app con dati di esempio, come tutte le immagini di questa pagina.</sub></p>

<table align="center">
  <tr>
    <td align="center" width="50%"><b>0,01% della batteria al giorno</b><br>è quello che usa µBattery a finestra chiusa</td>
    <td align="center" width="50%"><b>1% di differenza</b><br>da quello che la batteria conta per tutto il Mac</td>
  </tr>
  <tr>
    <td align="center"><b>7 giorni di cronologia</b><br>per ogni app, in watt e wattora</td>
    <td align="center"><b>9 MB da scaricare</b><br>e nient'altro da installare</td>
  </tr>
</table>

## Cosa mostra

- **Quanta batteria ha usato ogni app.** Nell'immagine qui sopra Safari ha usato il 18% di una carica completa in 24
  ore: 13.639 mWh, cioè 13,6 Wh. Puoi guardare anche gli ultimi 5 minuti, l'ultima ora, gli ultimi 7 giorni o il periodo
  da quando hai staccato l'alimentatore. Ogni app comprende i suoi processi di supporto.
- **Dove va il resto.** Lo schermo è misurato a parte, se il tuo Mac ha un sensore che lo misura: non tutti i modelli ce
  l'hanno. Quello che rimane (memoria, disco, Wi-Fi, porte) è indicato come altro hardware.
- **Cosa sta facendo un'app.** Fai clic e vedi il suo andamento e, finché è aperta, i processi, i risvegli della CPU, il
  disco e la memoria.
- **Come sta la batteria.** Autonomia al ritmo attuale, capacità reale, salute, cicli e temperatura, e per quanto tempo
  è rimasta sotto il 40%, sopra l'80% o con l'alimentatore collegato mentre il Mac era sveglio.
- **Chi tiene sveglio il Mac.** Quale app, con quale processo e da quanto tempo.
- **Nomi che si capiscono.** Accanto a `mds_stores` leggi «indice di Spotlight», accanto a `node` lo script che sta
  eseguendo.

I watt dicono quanto in fretta si scarica la batteria: a 8 W, quella da 74,5 Wh dell'immagine passa da piena a vuota in
circa 9 ore. Se in cima c'è un'app che non ti serve, chiudila e guarda se i watt scendono. µBattery non chiude mai
niente da sola, e in un browser non sa dirti quale scheda è la causa.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="images/it/app-dark.png">
    <img src="images/it/app-light.png" width="400" alt="I dettagli di un'app: i watt di adesso, l'energia nel periodo e da quando è aperta, il grafico delle ultime 24 ore e la sua attività.">
  </picture>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="images/it/battery-dark.png">
    <img src="images/it/battery-light.png" width="400" alt="I dettagli della batteria: carica effettiva, capacità in mAh, potenza, corrente, tensione e temperatura, poi per quanto tempo oggi è rimasta a ogni livello di carica.">
  </picture>
</p>

<p align="center"><sub>Fai clic su un'app, o sulla batteria, per vederne i dettagli.</sub></p>

### Ma il Mac non lo mostra già?

Solo in parte. **Impostazioni di Sistema › Batteria** ha i grafici di tutto il Mac, senza nominare le app. Il menu della
batteria elenca le app con un alto consumo di energia, ma non dice quanto consumano. Monitoraggio Attività ha l'«Impatto
energetico», un punteggio senza unità di misura che arriva al massimo a 12 ore prima: mette in fila le app, ma non dice
quanta batteria ha usato ognuna. µBattery dà watt e wattora per ogni app, li conserva per una settimana e li mostra come
percentuale di una carica completa.

### Nella barra dei menu

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="images/it/menu-dark.png">
    <img src="images/it/menu-light.png" width="400" alt="Il menu dell'icona, che mostra 8,4 W: batteria al 38% con 3 h 41 min di autonomia, le cinque app che consumano di più con i loro watt e le due che tengono sveglio il Mac.">
  </picture>
</p>

L'icona mostra quanti watt sta consumando il Mac in questo momento. Il suo menu elenca le app che hanno consumato di più
negli ultimi 5 minuti, con i loro watt in media: fai clic su una per aprirne i dettagli. Se chiudi la finestra, µBattery
sparisce dal Dock e continua a misurare finché non scegli **Esci da µBattery**.

Nello stesso menu ci sono altre due voci, disattivate finché non le scegli tu:

- **Apri al login**: µBattery si apre quando fai il login, senza finestra.
- **Avvisi sui consumi**: ti avverte, solo a batteria, quando un'app consuma molto (in media almeno 2 W in 5 minuti, e
  almeno un quinto di quello che consuma il Mac) o tiene sveglio il Mac per 15 minuti a schermo spento senza riprodurre
  audio. La prima volta macOS ti chiede il permesso. Puoi cambiare idea in **Impostazioni di Sistema › Notifiche**. Su
  un Mac senza batteria questa voce non c'è.

## Installazione

Serve un Mac con chip Apple, non Intel, e macOS 15 o successivo: li vedi in **menu Apple › Informazioni su questo Mac**.
Finora µBattery è stata provata su un solo Mac vero, un MacBook Pro con M6 e macOS 27. Su macOS 15 e 26 ha girato solo
sui Mac virtuali di GitHub, che non hanno né batteria né contatori di energia. Se sul tuo un numero manca o sembra
sbagliato, [manda le sue letture](https://github.com/Veeenz/ubattery/issues/new?template=mac_report.yml).

1. [Scarica uBattery.dmg](https://github.com/Veeenz/ubattery/releases/latest/download/uBattery.dmg), aprilo e trascina
   µBattery in Applicazioni. Scaricala solo da questa repo: le copie che trovi altrove non vengono da questo progetto.
2. Apri µBattery. macOS la blocca e dice che Apple non è in grado di verificare che non contenga malware, come fa con
   ogni app scaricata che Apple non ha controllato. Fai clic su **Fine**, non su Sposta nel Cestino.
3. Apri **Impostazioni di Sistema › Privacy e sicurezza**, scorri fino a **Sicurezza** e fai clic su **Apri comunque**
   accanto a µBattery. Il pulsante resta lì per circa un'ora dopo il passo 2.
4. Nella finestra che compare fai clic di nuovo su **Apri comunque**, poi inserisci la tua password o usa Touch ID. La
   password la chiede macOS: µBattery non la vede mai.
5. Cerca l'icona nella barra dei menu. Il grafico parte vuoto e si riempie mentre µBattery è aperta.

Va fatto una volta per ogni versione, perché µBattery non è autenticata da Apple.

<details>
<summary><b>Perché non è autenticata, e come faccio a fidarmi?</b></summary>

<br>

Apple controlla le app autenticate in cerca di malware. Per farne autenticare una serve un'iscrizione a pagamento come
sviluppatore Apple, 99 dollari l'anno, che questo progetto non ha.

Quello che puoi controllare è da dove arriva il file. GitHub compila ogni versione dal codice che vedi qui e ne firma
una registrazione. Con la [CLI di GitHub](https://cli.github.com), dopo `gh auth login`:

```bash
gh attestation verify ~/Downloads/uBattery.dmg --repo Veeenz/ubattery
```

Ti dice quale workflow ha compilato il file, e da quale versione di questa repo. Se preferisci non fidarti di nessun
file scaricato, compilala tu con i passi qui sotto: servono Rust e Xcode.

</details>

<details>
<summary><b>Manca il pulsante Apri comunque, o macOS dice che l'app è danneggiata</b></summary>

<br>

Prima controlla che il file scaricato sia integro. Questo comando deve dare lo stesso SHA-256 che GitHub mostra accanto
a `uBattery.dmg` nella [pagina della versione](https://github.com/Veeenz/ubattery/releases/latest). Se è diverso,
scaricalo di nuovo:

```bash
shasum -a 256 ~/Downloads/uBattery.dmg
```

Se è uguale, togli solo a questa app il contrassegno che macOS mette ai file scaricati:

```bash
xattr -dr com.apple.quarantine "/Applications/µBattery.app"
```

</details>

<details>
<summary><b>Compilarla dal codice</b></summary>

<br>

Servono [Rust](https://rustup.rs) 1.100 o successivo e Xcode 26 o successivo: Xcode completo, non solo gli strumenti da
riga di comando.

```bash
git clone https://github.com/Veeenz/ubattery.git
cd ubattery
./bundle.sh
open dist/µBattery.app
```

Quello che compili sul tuo Mac si apre senza nessun avviso.

</details>

<details>
<summary><b>Aggiornarla o toglierla</b></summary>

<br>

Per aggiornarla, esci da µBattery e sostituiscila con quella nuova: la cronologia resta. µBattery non va mai online,
quindi non può dirti che c'è una versione nuova. Per saperlo apri la
[pagina principale](https://github.com/Veeenz/ubattery) e in alto scegli **Watch › Custom › Releases**.

Per toglierla, disattiva **Apri al login**, esci da µBattery e cancella l'app insieme a
`~/Library/Application Support/uBattery`. Se avevi creato il collegamento per il terminale, cancella anche quello.

</details>

## Chiedi alla tua IA (MCP)

Se usi Claude, Codex o un'altra IA compatibile con [MCP](https://modelcontextprotocol.io), può leggere gli stessi
numeri. Chiedi con parole tue:

> Cosa mi sta scaricando la batteria?<br>
> Quanto ha consumato Safari da quando ho staccato l'alimentatore?<br>
> Chi tiene sveglio il Mac?

Prima [installa µBattery](#installazione) e aprila una volta. Poi, per Claude Code:

```bash
claude mcp add --scope user ubattery -- "/Applications/µBattery.app/Contents/MacOS/ubattery" mcp
```

Per Codex:

```bash
codex mcp add ubattery -- "/Applications/µBattery.app/Contents/MacOS/ubattery" mcp
```

In tutti e due, scrivi `/mcp` per vedere se è collegata. Per Grok Build (prima si chiamava Cursor), aggiungi questo a
`~/.cursor/mcp.json`:

```json
{
  "mcpServers": {
    "ubattery": {
      "command": "/Applications/µBattery.app/Contents/MacOS/ubattery",
      "args": ["mcp"]
    }
  }
}
```

<details>
<summary><b>Claude Desktop e gli altri client MCP</b></summary>

<br>

In Claude Desktop le stesse righe vanno in `~/Library/Application Support/Claude/claude_desktop_config.json`: esci da
Claude, aggiungile, poi riaprilo. Quasi tutti gli altri client le vogliono in un file loro. Se nel file c'è già un
`mcpServers`, aggiungi lì dentro solo la parte `ubattery`.

</details>

C'è un solo strumento, `battery_usage`, in sola lettura: la tua IA non può usarlo per chiudere un'app o cambiare
un'impostazione. Accetta un `period` (`5min`, `1h`, `24h`, `7d`, oppure `battery` per il tempo da quando hai staccato
l'alimentatore) e il nome di un'`app`.

## Nel terminale

L'app è anche un comando. Crea una volta sola un collegamento in una cartella del tuo `PATH`, per esempio quella di
Homebrew:

```bash
ln -s "/Applications/µBattery.app/Contents/MacOS/ubattery" /opt/homebrew/bin/
```

| Comando | Cosa risponde |
|---|---|
| `ubattery` | Batteria, watt di adesso, chi tiene sveglio il Mac, le app che hanno consumato di più nelle ultime 24 ore |
| `ubattery 1h` | Lo stesso per l'ultima ora. Anche `5min`, `7d` e `battery` (da quando hai staccato l'alimentatore) |
| `ubattery 7d safari` | Solo Safari, negli ultimi 7 giorni, con i suoi processi e il suo andamento |

<details>
<summary><b>Com'è fatta una risposta</b></summary>

<br>

Questa è la stessa risposta che riceve la tua IA. I puntini indicano le parti tagliate.

```text
µBattery, 2026-10-07 18:30 ora locale. Il punto separa i decimali.
ADESSO il Mac consuma 8.43 W: app 4.300 (CPU 3.280, GPU 0.990, Neural Engine 0.030), schermo 1.600, altro hardware 2.530. Media degli ultimi 5 minuti: 7.61 W.
BATTERIA 38% come dice macOS (carica effettiva 37.8%, 2431 di 6434 mAh), in uso, senza alimentatore. Autonomia: 3 h 41 min al ritmo degli ultimi 5 minuti, 3 h 21 min secondo macOS. …
Tengono sveglio il Mac: Terminale (caffeinate) da 2 h 16 min, Musica (audio) da 41 min.
…
APP CHE CONSUMANO DI PIÙ ADESSO, su 412 aperte, servizi di macOS compresi:
- Safari: 1.80 W, CPU 74%, GPU 11%, 535 risvegli/s, disco 4.5 MB/s, memoria 1935 MB, processi 23
- Terminale: 0.76 W, CPU 45%, GPU 0%, 322 risvegli/s, disco 2.7 MB/s, memoria 1170 MB, processi 14
…
APP CHE HANNO CONSUMATO DI PIÙ NEL PERIODO, con i Wh di ogni parte:
- Safari: 13.639 Wh = 18.31% di una carica (CPU 9.355, GPU 4.284)
- Terminale: 5.779 Wh = 7.76% di una carica (CPU 5.639, GPU 0.140)
…
```

</details>

Il comando funziona anche con µBattery chiusa: misura da solo in meno di un secondo, ma la cronologia delle app si ferma
a quando l'hai chiusa.

## Come misura

macOS conta già l'energia di ogni app. µBattery legge quei contatori, non tira a indovinare dalle percentuali di CPU.

| Cosa | Da dove arriva |
|---|---|
| Energia di CPU, GPU e Neural Engine di ogni app | I contatori del kernel, che mettono ogni app insieme ai suoi processi di supporto |
| Potenza di tutto il Mac | Il suo sensore di potenza (`PSTR`, nell'SMC). Su un Mac senza batteria dove segna 0, quella che arriva dal suo alimentatore (`PD0R`) |
| Potenza dello schermo | Il sensore della sua retroilluminazione (`PBLR`, nell'SMC). Dove manca o segna 0, lo schermo è contato con l'altro hardware |
| Altro hardware | Quello che resta: memoria, disco, Wi-Fi, porte, perdite di conversione |
| Carica, salute, cicli, temperatura | Il controller della batteria (`AppleSmartBattery` e `AppleSmartBatteryPack`), che si aggiorna una volta al minuto. Per la salute macOS tiene un numero suo, quindi Impostazioni di Sistema può scostarsi di qualche punto |
| Chi tiene sveglio il Mac | Le richieste che le app fanno a macOS, le stesse di `pmset -g assertions` |
| Com'è stata usata la batteria con µBattery chiusa | I registri di macOS sull'alimentazione, gli stessi di `pmset -g log`, e il suo diario della batteria |

Quando un servizio di macOS usa la CPU per conto di un'app, il kernel tiene traccia di chi l'ha chiesto e µBattery mette
quell'energia in conto all'app. La chiamata è `coalition_info_resource_usage`. Non passa dai contatori di energia di
IOReport: su macOS 27 [non si aggiornano più](https://github.com/vladkens/macmon#power-sources-and-macos-27) per i
programmi senza un permesso privato di Apple.

**Quanto è precisa?** Il controller della batteria tiene per conto suo il totale di quello che consuma il Mac
(`AccumulatedSystemLoad`). In 2 h 45 min di uso normale, a batteria e in carica, ha contato 33,4 Wh e µBattery 33,7 Wh:
l'1% di differenza. Per una singola app non c'è un secondo contatore con cui fare il confronto: il suo numero è quello
che ha contato il kernel di macOS.

<details>
<summary><b>Perché non <code>powermetrics</code>?</b></summary>

<br>

I watt li mostra, ma solo quelli del chip. Vuole `sudo`, si usa dal terminale, non tiene una cronologia, e anche il suo
valore per ogni processo è un impatto energetico.

</details>

### Quanto consuma µBattery

Questo è quello che macOS conta per µBattery. Puoi verificarlo sul tuo Mac: µBattery è nella sua stessa tabella.

| | Potenza | CPU | Memoria |
|---|--:|--:|--:|
| Nella barra dei menu, a finestra chiusa | da 0,1 a 0,4 mW | 0,1% | da 20 a 30 MB |
| Con la finestra in vista | 2,4 mW | 0,9% | 110 MB |

<sub>MacBook Pro con M6, macOS 27.0, a batteria, dicembre 2026. La percentuale di CPU è riferita a un solo core. Con la
finestra in vista µBattery misura ogni 2 secondi, altrimenti ogni 10.</sub>

## Privacy

- **µBattery non va mai online.** Nessun account, nessuna telemetria, nessun controllo degli aggiornamenti.
  [SECURITY.md](../SECURITY.md), in inglese, spiega come controllare.
- **La cronologia è in una sola cartella,** `~/Library/Application Support/uBattery`. L'energia di ogni app resta per 8
  giorni, uno in più di quelli che mostra la finestra, e il livello della batteria per 31. I nomi e i percorsi delle app
  e degli script che ha visto restano finché non cancelli la cartella.
- **La tua IA vede questi dati solo se la colleghi tu,** o se le lasci eseguire comandi sul Mac. Nelle risposte ci sono
  i nomi e i percorsi delle tue app e dei tuoi script, quanto hanno consumato e come ricarichi la batteria. Arrivano a
  quell'IA e valgono le sue condizioni d'uso, come per qualsiasi altra cosa che le mostri.

I dettagli sono in [PRIVACY.md](../PRIVACY.md), in inglese.

## Limiti

- Apple non documenta alcuni di questi contatori, quindi un aggiornamento di macOS può cambiarli. In una macchina
  virtuale non esistono, e le app restano a zero.
- Quello che il Mac consuma in standby non viene contato.
- La cronologia delle app comincia la prima volta che apri µBattery e ha dei buchi per i periodi in cui era chiusa. Per
  evitarli, attiva **Apri al login**.
- Di un singolo processo macOS dice solo l'energia della CPU, e solo se il processo è tuo. Gli altri sono contati nel
  totale della loro app o del loro servizio.
- Parla inglese e italiano, e segue la lingua del Mac. [Per aggiungerne un'altra](../CONTRIBUTING.md#add-a-language)
  basta un file.

## Scritta con l'IA

Claude Code ha scritto il codice, i test e questa pagina. [Una persona](https://github.com/Veeenz) decide cosa fa
µBattery, la usa sul proprio Mac e pubblica ogni versione, ma non ha letto una riga di codice. Quindi non fidarti sulla
parola. Puoi controllare:

- **I test.** Più di 40 girano a ogni modifica del codice, e uno fa clic nella finestra vera. I Mac di GitHub non hanno
  batteria né contatori di energia, quindi le letture vere e proprie si provano solo su un Mac vero.
- **I numeri.** Questa pagina dice [come sono stati misurati](#come-misura), così puoi rifarlo.
- **I file da scaricare.** Li compila GitHub da questo codice. [Installazione](#installazione) spiega come verificarlo,
  sotto «Perché non è autenticata».
- **Le regole.** Quelle che l'IA deve seguire sono in [AGENTS.md](../AGENTS.md).

## Contribuire

Gli aiuti più utili sono le segnalazioni di errori, le misure fatte su altri Mac e le traduzioni. I pochi comandi che
servono sono in [CONTRIBUTING.md](../CONTRIBUTING.md), in inglese.

## Grazie

A [Zed](https://zed.dev) per GPUI e a [Longbridge](https://github.com/longbridge/gpui-kit) per GPUI Kit, che disegnano
la finestra, e a [Lucide](https://lucide.dev) per le sue icone. La forma di questa pagina e delle regole per le IA viene
da [rustyfiles](https://github.com/gelenmedya/rustyfiles).

## Licenza

[MIT](../LICENSE). Le licenze delle librerie che usa sono dentro l'app, in `Contents/Resources/Licenses.txt`.
