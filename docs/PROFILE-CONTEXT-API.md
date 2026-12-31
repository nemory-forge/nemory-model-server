# NMS-API für Profilinformationen und Kontextwahl

Der aktuelle Vertrag verwendet die versionierten Pfade aus der [API-Übersicht](API.md).

## Tokenprüfung und Fähigkeitsangaben

`GET /v1/server` meldet den Endpunkt unter
`capabilities.tokenPreflight: {"path":"/v1/profiles/{id}/token-preflight","requiresLoadedModel":true}`.
Bei llama.cpp ist der Token-Preflight für geladene Profile verfügbar. Für Strata prüft der
NMS-Gateway beim Laden eines kompatiblen Qwen4-Profils die freigegebene Strata-Control-Version
0.1.89, 0.1.97, 0.1.98 oder 0.1.99, die geprüfte Serverdatei und die Antwort des Tokenizers. Clients prüfen am geladenen
Profil in `GET /v1/models` den Wert `nmsOperations.exactTokenPreflight: true`. Die Route existiert
bereits in NMS 1.0.30 für llama.cpp. NMS 1.0.36 unterstützt die geprüfte Serverdatei von Strata Control 0.1.99.

Sende an `POST /v1/profiles/{id}/token-preflight` denselben Text-Chat-Body wie an
`POST /v1/chat/completions`. Setze die URL-kodierte Profil-ID in den Pfad und sende dieselben
`messages`, `tools`, `tool_choice` und Reasoning-Vorgaben, soweit sie in der geplanten Anfrage
vorkommen. Beim Werkzeug-Replay gehören der frühere Assistentenaufruf sowie das dazugehörige
Werkzeugergebnis in `messages`. Die üblichen Chat-Zugriffsrechte gelten. Der Preflight löst weder
einen Modellstart noch eine Generierung aus und verändert den Besitzer des Prompt-Caches nicht.

Bei Strata verwendet NMS intern Stratas Chat-Tokenizer und dieselbe wiederhergestellte
Reasoning-Historie wie Chat Completions. Die Prüfung verändert dabei die Reihenfolge der
gespeicherten Reasoning-Einträge nicht. Sie bestätigt die Kontextgröße beim geladenen Modell.
Der Text-Preflight erwartet einen vollständigen Chat. Bilder, serverseitiges Strata-MCP und das
Fortsetzen einer unfertigen Assistentenantwort werden abgewiesen. Die Anthropic-Zählroute für
Messages bleibt separat unter `POST /v1/messages/count_tokens` verfügbar.

```json
{"model":"example-qwen4-profile","inputTokens":334,"activeContextTokens":8192,"availableOutputTokens":7858}
```

`availableOutputTokens` ist der verbleibende Platz im aktiven Kontextfenster. Ein separates
Ausgabelimit des Profils oder der Anfrage gilt weiterhin. Die Antwort enthält Zahlen und die
Profil-ID. Nachrichtentexte, gerenderte Prompts und einzelne Token-IDs bleiben intern.

| HTTP | Fehlercode | Bedeutung |
| --- | --- | --- |
| 400 | `token_preflight_invalid` | Die Text-Chat-Anfrage oder eine ihrer Optionen wird für diese Prüfung nicht unterstützt. |
| 409 | `model_not_loaded` | Das Profil ist ungeladen oder schläft. |
| 501 | `strata_endpoint_unavailable` | Das geladene Strata-Profil bietet keine geprüfte Chat-Tokenzählung. |
| 502 | `token_preflight_failed` | Die Eingabetokenzahl oder der aktive Kontext konnte nicht verifiziert werden. |

Die Einzelrouten `/apply-template` und `/tokenize` für llama.cpp laden im verwalteten Gateway
ebenfalls kein Modell und ändern den Cache-Besitzer nicht. Der Strata-Tokenizer bleibt intern.

Der Katalog veröffentlicht bestätigte Profilfähigkeiten aus `config/model-api-metadata.json`.
`capabilities.reasoning` erscheint erst mit einem praktischen Nachweis. In diesem Fall ist
`nmsReasoningSource` am Modellobjekt `runtime_probe`. Der Agent fordert die Prüfung nach
bewusster Modellauswahl mit `verifyReasoning: true` am Ladeendpunkt an. Beim Lesen des
Katalogs bleibt der Modellzustand erhalten. Siehe [Reasoning-Prüfablauf und Statuswerte](API.md#gezielte-reasoning-prüfung).
Für Reasoning bindet `reasoningFingerprint` die Stufen an Modelldatei und Chatvorlage.
Ein Wechsel der GPU, der llama.cpp-Version oder der Kontextgröße entfernt sie nicht.
Für weitere Laufzeitfähigkeiten gilt weiterhin der vollständige `fingerprint` aus Modelldatei,
Profil und Laufzeit. Den vollständigen Fingerprint liefert
`node profile-metadata.cjs --fingerprint <GPU-Preset> <Profil-ID> <Build> <cuda|vulkan>`.
Die Datei hat `schemaVersion: 1` und ein Objekt `profiles`. Jeder Eintrag enthält
`fingerprint` und die bestätigten `capabilities`. Beispiel für einstellbares Reasoning:

```json
{"parameter":"reasoning_effort","options":["none","low","medium","xhigh"],"default":"xhigh","streamField":"choices[].delta.reasoning_content"}
```

Bestätigtes festes Reasoning kann `{"mode":"fixed"}` melden. `streamField` ist optional
und setzt eine beobachtete getrennte Ausgabe im Chat-Stream voraus. Fehlende Angaben
bedeuten unbekannt. `false` bezeichnet bestätigte fehlende Unterstützung.

Für die Anzeige kombiniert der Client `displayName` und, wenn vorhanden, `quantization`.
Die stabile `id` bleibt der Wert für `model`. Kontextwerte stehen in `limits` und
`contextOptions`. Ein gespeicherter Reasoning-Standard steht zusätzlich in
`generationDefaults.reasoning`. Er greift bei Chat Completions und beim Token-Preflight
genau dann, wenn die Anfrage keine eigene Reasoning-Vorgabe enthält. Über die erweiterte
Profilverwaltung lässt sich `settings.reasoningDefault` auf eine bestätigte Option oder
auf `null` für Automatisch setzen.

Seit 1.0.10 erhalten automatisch neu angelegte Profile IDs aus dem Namen der
GGUF-Datei einschließlich der Variante und Quantisierung. Ein abschließender
Kontextzusatz wie `-8k` und die Nummer einer mehrteiligen GGUF-Datei entfallen.
Bei identischer Basis-ID erhält das weitere Profil einen eindeutigen Zahlzusatz.
Die Änderung gilt bei der Profilneuanlage.

Zur gezielten Abnahme eines bereits geladenen, freien Profils dient
`node app/network/check-profile-capabilities.cjs --base <Origin> --model <ID>`.
Optional sind `--ca`, `--key-file` und `--preset` für den Fingerprint. Der Test verwendet
synthetische Eingaben, prüft den getrennten Reasoning-Ausgabekanal und zwei Tool-Runden
und gibt einen geprüften Kandidaten für den Metadateneintrag aus. Mit `--preset` und
`--store` übernimmt er bestätigte Ergebnisse in den Katalog der geprüften Installation.
Beim Start übernimmt der Server ältere Reasoning-Nachweise, wenn er den gespeicherten
vollständigen Fingerprint mit dem aktuellen Modell und einer der letzten 128
Buildnummern reproduzieren kann. Für einen älteren bekannten Quellbuild kann dasselbe
Prüfprogramm mit `--model <ID> --preset <GPU-Preset> --original-build <Build>
--original-backend <cuda|vulkan> --store` den Eintrag ohne Inferenz übernehmen.

Ein nachgewiesener Kontextüberlauf wird als `error.code: "context_length_exceeded"`
gemeldet. Vor dem Stream bleibt der HTTP-Status des Backends erhalten. Nach Streambeginn
folgt ein SSE-Fehler ohne `[DONE]`. Die Anfragedetails können Worker-Wartezeit, Ladezeit
und die Zeit seit Anfragebeginn bis zu Backend-Headern und zum ersten SSE-Ereignis ausweisen.

`/v1/responses` und `/responses` erkennen `response.completed` und `response.incomplete`
als Terminalereignisse. Bei `response.failed` meldet der Gateway ein redigiertes
SSE-Fehlerereignis mit Anfrage-ID. EOF ohne Terminalereignis bleibt
`upstream_stream_incomplete`. Für Chat Completions gilt weiterhin `[DONE]`.

HTTP und HTTPS liefern denselben lesenden Modellkatalog. Nemory kann die Angaben auch bei entladenen Profilen abrufen.

## Modellkatalog

- Serverinformationen liefern Version, Windows-App-Version, Backend und GPU-Zuordnung sowie die unterstützten API-Funktionen. Neue Felder bleiben für ältere Clients optional.
- Ein Modellprofil liefert eine stabile API-ID, Anzeigename, Modelltyp, Architektur, Parameterzahl, Quantisierung und Modellrevision, soweit diese Angaben ermittelt werden können. Der Ladezustand und die zugeordnete GPU bleiben Teil des Eintrags.
- Der Katalog meldet bestätigte Modalitäten, Streaming und Nutzungsdaten, native Tool-Aufrufe, JSON-Modus, erzwungenes JSON-Schema und Prompt-Cache. Unterstützte Anfrageparameter können ihre bestätigten Standardwerte, Wertebereiche oder Auswahlwerte angeben. Dazu gehören Reasoning, Temperatur, Top-P, Top-K, Seed und Antwortlänge.
- `limits.contextTokens` beschreibt das konfigurierte Kontextfenster. Eine getrennte optionale Angabe beschreibt die tatsächlich geladene Größe. Die vom Modell angegebene Kontextgröße, die konfigurierte Größe und das separate Ausgabelimit bleiben unterscheidbar.
- Nemory kann weitere eingerichtete Kontextprofile derselben Modelldatei mit ihrer jeweils eigenen API-ID auswählen. Der Server verknüpft diese Profile ohne Veröffentlichung lokaler Dateipfade.

## Kontextwahl in Windows und Nemory

Bei llama.cpp bietet die Windows-App **Standard**, **4K**, **8K**, **16K**, **32K**, **64K**, **128K**, **256K**, **512K**, **1 Mio.** und eine direkte Zahleneingabe. **Standard** setzt die Profilkonfiguration auf `0` und übernimmt den Modell- oder Serverstandard. Clients lesen die für das Profil gültigen Optionen aus `contextOptions` und prüfen ihre Schreibberechtigung über `capabilities.contextManagement.authorized`. Den Strata-Kontext legst du in den Modelleinstellungen in NMS fest. Bei automatischer Kontextwahl dient der dort gewählte Wert als Obergrenze.

- **Vorhandenes Profil auswählen.** Nemory sendet die gewünschte Modell-ID im Feld `model`.
- **Benutzerdefinierten Wert speichern.** Eine eigene Verwaltungsoperation ändert die Kontextgröße des ausgewählten Windows-Profils. Beispielsweise speichert Nemory `12000` Token für dieses Profil. Die API-ID bleibt stabil. Das Windows-Einstellungsfenster zeigt den gespeicherten Wert nach dem Neuladen an.
- **Nur für diesen Ladevorgang.** Ein optionaler Ladeauftrag kann einen eigenen Kontext für die aktuelle Modellinstanz anfordern. Die Profilkonfiguration bleibt davon getrennt.

Die dauerhafte Änderung nutzt dieselbe Profilvalidierung wie die Windows-App. NMS prüft zusätzlich die für Modell und Speicher sinnvolle Größe. Nur ausdrücklich freigegebene Verwaltungsclients erhalten Schreibzugriff. Bei einem geladenen Profil wird die Änderung mit der laufenden Modellnutzung abgestimmt. Die API meldet den gespeicherten und den aktiven Wert getrennt, falls die neue Größe erst mit dem nächsten Laden greift. Bei einem fehlgeschlagenen Wechsel gilt die letzte funktionierende Konfiguration weiter. Anfrage-ID und stabiler Fehlercode ermöglichen die Zuordnung.

## HTTP-Vertrag

`GET /v1/server` meldet die Unterstützung unter `capabilities.contextManagement`. `savePath` und `loadPath` enthalten die jeweiligen Pfade. `requiresHttps` ist `true`. Ab NMS 1.0.2 ist `authorized` über HTTPS `true`, wenn der Schlüsselmodus aktiv ist und der verwendete API-Schlüssel für die Profilverwaltung freigegeben ist. In der Windows-App lässt sich die Freigabe unter **API & Zugang → API-Schlüssel → Schlüssel bearbeiten** setzen oder entziehen. Die Änderung gilt ab der nächsten Anfrage.

`GET /v1/models` liefert je konfiguriertem Profil `contextOptions.configuredTokens`, `contextOptions.presets` sowie `contextOptions.custom.minimumTokens` und `maximumTokens`. Die Obergrenze berücksichtigt die Modellangabe, soweit sie aus dem GGUF gelesen werden kann. `contextProfiles` nennt andere Profil-IDs derselben Datei mit ihrem `contextTokens`-Wert. `limits.activeContextTokens` ist optional und setzt ein geladenes Profil mit gemeldetem Laufzeitwert voraus. `contextOptions.temporary` kennzeichnet einen laufenden temporären Kontext. Nullwert `0` in den Kontextoptionen steht für **Standard**.

`PATCH /v1/profiles/{id}/context` speichert die gewünschte Größe. `expectedContextTokens` ist optional und schützt vor dem Überschreiben einer parallelen Änderung.

```json
{"model":"qwen-9b","contextTokens":12000,"expectedContextTokens":8192}
```

`POST /v1/profiles/{id}/load` mit demselben Anfragekörper lädt den Kontext temporär. Ein regulärer Ladeaufruf ohne JSON-Body verwendet wieder den gespeicherten Wert. Beide Verwaltungsantworten enthalten `contextTokens` für den gespeicherten Wert und `applyOnNextLoad`. Wenn das Modell direkt geladen wurde, enthält die Antwort außerdem `activeContextTokens`.

JSON-Fehler enthalten `error.code` und `error.request_id`. Ab NMS 1.0.2 lautet der gemeinsame Fehlercode `context_management_forbidden` bei fehlender Freigabe oder bei HTTP (Status 403). Weitere Fehlercodes sind `context_changed`, `context_above_model_limit`, `model_switch_busy`, `insufficient_shared_ram` und `context_load_failed`.

## Client-Integration prüfen

1. Kontextoptionen, konfigurierte und aktive Größe sowie verwandte Profile im Modellkatalog prüfen.
2. Mit einem Testprofil einen gültigen Wert und den Standard speichern. Speichergrenzen, belegte Profile und fehlenden Verwaltungszugriff prüfen.
3. Mit einem temporären Wert laden und anschließend prüfen, dass ein regulärer Ladevorgang wieder den gespeicherten Wert verwendet.

Ein Katalogabruf liest die Profildaten. Ein gewöhnlicher Chat-Aufruf nutzt das ausgewählte Profil. Kontextänderungen erfolgen über die dafür vorgesehenen Operationen.

## Erweiterte Profilverwaltung ab 1.0.3

Die bisherigen Kontext-Endpunkte und Freigaben gelten weiter. Ein berechtigter Ladeaufruf mit 12.000 Tokens darf beispielsweise mit 12.032 aktiven Tokens erfolgreich sein. llama.cpp richtet das Kontextfenster aus. Verwende für die Profilkonfiguration weiterhin den angeforderten Wert und für die Ausführung den von NMS gemeldeten aktiven Wert.

Unter **API & Zugang → API-Schlüssel → Schlüssel bearbeiten** schaltet **Erweiterte Profilverwaltung erlauben** die zusätzlichen Aktionen pro Schlüssel frei. `GET /v1/server` meldet die Endpunkte und die Berechtigung unter `capabilities.profileManagement`. Der Wert `authorized` berücksichtigt HTTPS und den Schlüssel dieser Anfrage. Reguläre Modellabfragen, Chats, Lade- und Entladeaufrufe arbeiten mit der bisherigen Berechtigung. Neue Verwaltungsanfragen erhalten bei fehlender Freigabe HTTP 403 `profile_management_forbidden`.

| Aufruf | Verhalten |
| --- | --- |
| `GET /v1/profiles/{id}` | Gespeicherte `settings`, Profil-`revision` und die `fields` mit Typen, erlaubten Werten, Grenzen und `loadOverride`. Bei einem erweiterten temporären Ladevorgang sind `temporaryOverrides` zusätzlich verfügbar. |
| `PATCH /v1/profiles/{id}` | Teiländerung an `settings`. Optional schützt `expectedRevision` aus dem GET vor einer zwischenzeitlichen Profiländerung. `null` entfernt einen optionalen Profilwert und lässt eine vorhandene gemeinsame Vorgabe oder die Laufzeit greifen. |
| `POST /v1/profiles/{id}/duplicate` | Neue Modell-ID über `newModel`, optional eigene `settings`. Die Kopie nutzt dieselbe lokale Modelldatei und lädt beim Start nicht automatisch. |
| `POST /v1/profiles/{id}/load-preflight` | Prüft `model` und optional `overrides`. Meldet GPU-Platz, freien RAM, geschätzten RAM- und verfügbarenfalls geschätzten VRAM-Bedarf. `admission` ist `available`, `busy`, `blocked` oder `recheck_after_unload`. Die Vorschau entlädt und lädt keine Modelle, reserviert keinen Speicher und ist keine Zusage für einen späteren Ladevorgang. |
| `POST /v1/profiles/{id}/load` | `overrides` sind für den aktuellen Modelllauf aktiv. Der nächste reguläre Ladeaufruf, ein notwendiger Wechsel auf dem betroffenen Platz oder die Entladung des betreffenden Profils setzt sie zurück. `contextTokens` zusätzlich auf oberster Ebene ist in dieser Variante ungültig. |
| `GET /v1/profiles/{id}/load-status` | Meldet `gpuSlot`, den Backend-`state` und eine optionale NMS-`phase` (`queued`, `unloading`, `checking`, `loading`, `loaded`, `failed`). |
| `GET /v1/cache` | SSD-Cache-Belegung für den Server oder optional `GET /v1/profiles/{id}/cache` für ein Profil. Die Antwort enthält Größen und Profil-IDs. |
| `DELETE /v1/profiles/{id}/cache` | Löscht die SSD-Cache-Dateien des angegebenen Profils. Mit `scope=session` beschränken GET und DELETE den Zugriff auf den verwendeten Schlüssel und die über `X-NMS-Cache-Session` angegebene Chat-Session. Diese Variante benötigt einen gültigen Schlüssel und HTTPS. |

```json
{
  "model": "qwen-9b",
  "settings": {
    "displayName": "Qwen 9B",
    "description": "Profil für kurze Antworten",
    "temperature": 0.3,
    "maxOutputTokens": 1024,
    "gpuSlot": 1
  },
  "expectedRevision": "<revision aus dem GET>"
}
```

```json
{
  "model": "qwen-9b",
  "overrides": {
    "contextTokens": 12000,
    "gpuSlot": 2,
    "gpuLayers": "auto",
    "ramBudgetMiB": 8192
  }
}
```

Gespeicherte Einstellungen umfassen auch Top-P, Top-K, Min-P, Wiederholungsstrafe, Seed, Flash Attention, KV-Cache-Format sowie Profilgrenzen für RAM und Prompt-Cache. Der `reasoning`-Profilwert erlaubt den Laufzeitstandard und `auto`. Für einzelne Chat-Anfragen gibt der Client die vom konkreten Modell unterstützten Sampling- und Reasoning-Parameter direkt mit. Die Profildaten und die Profil-ID bleiben dabei erhalten.

Eine dauerhafte Änderung der geladenen Backend-Einstellungen entlädt das betroffene Modell, wenn es inaktiv ist. Die Antwort meldet `applyOnNextLoad`. Änderungen von Anzeigename oder Beschreibung werden direkt im Katalog sichtbar. Laufende Anfragen haben Vorrang. Ein temporärer Ladevorgang prüft den Speicher erneut und stellt bei einem Fehler die vorherige Konfiguration und zwischenzeitlich entladene Modelle wieder her, soweit das Backend verfügbar bleibt. Fehler sind über `error.code` und die `X-Request-ID` unter **Monitoring → Anfragen & Logs** nachvollziehbar.
