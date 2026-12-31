# Nemory Model Server API

Seit 1.0.14 nutzen der Modellkatalog und die Serververwaltung einheitliche `/v1`-Pfade. JSON-Antworten verwenden `Content-Type: application/json`. Streaming bleibt Server-Sent Events. Die Modell-ID ist in allen Routen dieselbe. Verwende URL-Kodierung, wenn du eine ID in einen Pfad einsetzt.

## Server und Modellclients

| Methode und Pfad | Inhalt |
| --- | --- |
| `GET /health` | Erreichbarkeit mit `status: "ok"` |
| `GET /v1/server` | `version`, optional `appVersion`, llama.cpp in `software` und `build`, `gpus` sowie `capabilities` und `api_key_required` |
| `GET /v1/models` | Liste der Profile mit `object: "list"` und `data` |
| `GET /v1/models/{id}` | Einzelnes Modellprofil im selben Format wie ein Eintrag in `data` |
| `POST /v1/chat/completions` | Chat, Streaming, Tool-Aufrufe und Reasoning, soweit das Profil sie unterstützt |
| `POST /v1/embeddings` | Vektoren für passende Profile |
| `POST /v1/responses` | Zustandslose Responses für unterstützte Profile |
| `POST /v1/messages`, `POST /v1/messages/count_tokens` | Anthropic-kompatible Nachrichten und Tokenzählung für unterstützte Profile |
| `POST /v1/completions`, `POST /v1/rerank` | Textgenerierung und Reranking, soweit Profil und Laufzeit sie unterstützen |

Chat und Katalog verwenden OpenAI-kompatible Pfade. Die Profilverwaltung ist eine NMS-Erweiterung. Verwende `/v1/server` und `/v1/models`. Die früheren Netzwerkpfade `/server-info.json` und `/models` liefern ab 1.0.15 HTTP 404 mit `route_not_found`. Ersetze `{id}` in Pfadvorlagen durch die URL-kodierte Profil-ID.

Pi verwendet `POST /v1/chat/completions` für llama.cpp und Strata. Der Wert von `model` ist die exakte NMS-Profil-ID aus `GET /v1/models`. Für die normale Chat-Nutzung reicht ein regulärer API-Schlüssel. Die [Pi-Anleitung](pi-client.md#deutsch) erklärt die Einrichtung mit HTTPS und öffentlichem Serverzertifikat.

## Modelleintrag

```json
{
  "id": "gemma-4-26b-a4b-it-ud-iq3_s",
  "object": "model",
  "displayName": "Gemma 4 26B",
  "quantization": "UD-IQ3_S",
  "status": {"value": "unloaded"},
  "nmsGpuSlot": 1,
  "nmsPromptCacheEnabled": false,
  "limits": {"contextTokens": 128000, "modelContextTokens": 262144},
  "capabilities": {
    "reasoning": {
      "parameter": "chat_template_kwargs.enable_thinking",
      "options": [false, true],
      "default": false,
      "responsesEfforts": ["none", "high"]
    }
  },
  "nmsReasoningSource": "runtime_probe"
}
```

| Felder | Bedeutung |
| --- | --- |
| `id`, `displayName`, `quantization`, optional `revision` und `type` | Stabile Profil-ID für API-Aufrufe, Name für die Anzeige und Angaben zur Datei |
| `status.value`, `nmsGpuSlot`, `nmsPromptCacheEnabled` | Ladezustand, zugeordneter GPU-Platz und Information zur SSD-Sicherung, soweit verfügbar |
| `limits.contextTokens`, `limits.activeContextTokens`, `limits.modelContextTokens`, `limits.maxOutputTokens` | Konfigurierter Kontext, aktuell wirksamer Kontext, Modellangabe und separat gesetztes Ausgabelimit. Der aktive Kontext ist nur bei verfügbarer Laufzeitangabe enthalten. |
| `capabilities`, `modalities` | Merkmale des Profils. Bei Reasoning erscheinen ausschließlich praktisch geprüfte Werte. Ohne gültigen Nachweis fehlt `capabilities.reasoning`. |
| `nmsReasoningSource` | `runtime_probe`, sobald ein gültiger praktischer Nachweis vorliegt. Der Nachweis kann Optionswerte, `{"mode":"fixed"}` oder `false` für bestätigte fehlende Unterstützung enthalten. |
| `generationDefaults`, `contextOptions`, `contextProfiles` | Optionale Profilvorgaben, erlaubte Kontextgrößen und verwandte Profile derselben Datei |
| `runtimeSettings` | Optional bei erkannter llama.cpp-Laufzeit. `supportedFields` nennt Optionen des Builds. `configured` nennt die Profilwerte, `loaded` erscheint bei geladenem Profil. `files` meldet die Zuordnung externer Gewichte und eines Entwurfsmodells als boolesche Werte. |
| `nmsRuntime`, `nmsOperations` | Laufzeitkennung und gemeldete Operationen, soweit verfügbar. Strata-Profile bieten Chat Completions, zustandslose Responses und Anthropic Messages mit Tokenzählung. `nmsRuntime: "strata"` und `nmsOperations.exactTokenPreflight: true` kennzeichnen ein geladenes Strata-Profil mit geprüfter Chat-Tokenzählung. |
| `architecture`, `context_length`, `created`, `owned_by`, `aliases`, `tags` | Kompatibilitätsangaben, soweit verfügbar. `context_length` kann die Modellangabe sein. Für den aktiven Kontext verwende `limits.activeContextTokens` oder den Token-Preflight. |

Die Startargumente, das rohe Preset und lokale Datei- und Cache-Pfade des Workers bleiben intern. Die Windows-App liest interne Daten über ihren geschützten Loopback-Zugriff. Der öffentliche Katalogabruf liest Profile, ohne sie zu laden oder neu einzulesen.

Die Runtime-Angaben stehen auch bei entladenen Profilen zur Verfügung. Sie beschreiben die vom Build erkannten Optionen und die konfigurierten Werte. GPU-Belegung und tatsächliche Tensor-Verteilung werden separat gemessen. Die Profilverwaltung bietet die freigegebenen skalaren Felder über `GET /v1/profiles/{id}` an. Dateipfade und freie Tensor-Zuordnungen werden in der Windows-App eingerichtet.

Bei konfigurierten GPUs meldet `GET /v1/server` den Betriebsmodus als `gpuMode` (`single`, `separate` oder `shared`). Jeder Eintrag in `gpus` beschreibt eine physische GPU. `slot` bezeichnet ihren stabilen GPU-Platz und `workerSlot` den zugehörigen Worker. Im gemeinsamen Betrieb haben die beteiligten Karten denselben Worker.

`nmsGpuSlot` bezeichnet den aktuell zuständigen Worker. `nmsGpuDevices` nennt die beteiligten Geräte, soweit verfügbar. `nmsConfiguredGpuSlot` ist die gespeicherte Zuordnung für den getrennten Betrieb. Wenn dieser Platz im getrennten Betrieb fehlt, bleibt das Profil im Katalog, `nmsGpuAssignmentMissing` wird gesetzt und ein Ladeversuch meldet `profile_gpu_unavailable`. Die Profil-ID gilt in allen Betriebsarten.

Beim kurzen Moduswechsel kann eine neue Anfrage HTTP 503 mit `gpu_mode_switching` erhalten und später wiederholt werden. Die speicherbezogene Vorprüfung kann `devices` mit den Schätzwerten pro Gerät und `insufficient_device_vram` ausweisen.

Beim Laden kann der Gateway `model_extra_shard_required`, `model_auxiliary_file_missing`, `model_draft_required`, `profile_runtime_option_unsupported` oder `memory_policy_invalid` zurückgeben. Die Fehlerantwort enthält `error.request_id`. Bei einem fehlenden Zusatz steht in `error.details.field` gegebenenfalls das betroffene Feld.

## Reasoning in Responses

Für `POST /v1/responses` mit oder ohne Streaming wählt der Client das Profil über `model`. Sende `reasoning.effort` nur mit einem Wert aus `capabilities.reasoning.responsesEfforts` des gewählten Profils. Die Liste steht in `GET /v1/models/{id}` und `GET /v1/models`. Bei einem fehlenden Feld lässt der Client `reasoning.effort` weg. Das gilt auch für ältere Server, feste Stufen und Profile ohne bestätigte Einstellung.

Für llama.cpp gibt NMS eine bestätigte Stufe unverändert als `reasoning_effort` weiter. Bei Profilen mit bestätigtem `chat_template_kwargs.enable_thinking` werden `none` und `high` in `false` und `true` übersetzt. Strata liest die bestätigte Stufe direkt aus `reasoning.effort`.

Ohne `reasoning.effort` gilt das bisherige Verhalten der Laufzeit und des Profils. Direkt gesendete Laufzeitparameter werden weitergereicht. Ein widersprüchlicher Parameter neben `reasoning.effort` führt zu HTTP 400 mit `conflicting_reasoning_effort`. Eine unbestätigte Stufe führt zu HTTP 400 mit `unsupported_reasoning_effort`.

`responsesEfforts` beschreibt die Annahme der Einstellung. Welche Reasoning-Elemente der Client in der Antwort erhält, hängt vom Responses-Handler der Laufzeit ab.

Bei llama.cpp prüft NMS anhand einer lokalen Tokenzählung, ob die Laufzeit gruppierte Responses-Funktionen (`tools[].type: "namespace"`) und die Auswahl einer Funktion aus der Gruppe verarbeitet. Bei positivem Nachweis reicht NMS die Gruppen unverändert durch. Andernfalls übersetzt NMS die Gruppen und ihre Auswahl in einzelne Funktionen. Responses-Aufrufe und Streaming-Ereignisse behalten gegenüber dem Client die ursprünglichen Felder `name` und `namespace`. Die Call-IDs bleiben beim Werkzeug-Replay gleich. `/v1/responses/input_tokens` verwendet dieselbe Übersetzung, sofern die Laufzeit den Zählpfad bereitstellt. Strata erhält die Gruppen im Originalformat.

## Profilverwaltung und Cache

| Methode und Pfad | Aufgabe |
| --- | --- |
| `GET`, `PATCH /v1/profiles/{id}` | Einstellungen, erlaubte Felder und Revision abfragen oder ändern |
| `PATCH /v1/profiles/{id}/context` | Kontextgröße dauerhaft speichern, mit separater Kontextfreigabe |
| `POST /v1/profiles/{id}/duplicate` | Ein weiteres Profil derselben Modelldatei anlegen |
| `POST /v1/profiles/{id}/load` | Regulär laden oder mit passender Freigabe temporäre Werte setzen |
| `POST /v1/profiles/{id}/unload` | Profil entladen |
| `GET /v1/profiles/{id}/load-status` | `state`, `gpuSlot` sowie optional `phase` und `reasoningVerification` |
| `POST /v1/profiles/{id}/token-preflight` | Eingabetokens und aktiven Kontext einer Textanfrage am geladenen Modell ermitteln. Siehe [Tokenprüfung und Fähigkeitsangaben](PROFILE-CONTEXT-API.md#tokenprüfung-und-fähigkeitsangaben) für Anfrage, Strata-Voraussetzungen und Fehlercodes. |
| `POST /v1/profiles/{id}/load-preflight` | RAM und VRAM für einen möglichen Modellstart prüfen |
| `GET /v1/cache` | Gesamtbelegung des SSD-Caches |
| `GET`, `DELETE /v1/profiles/{id}/cache` | Cache für ein Profil abfragen oder löschen, optional mit `scope=session` |

Bei den Profilpfaden steht die Modell-ID in der URL. `POST /v1/profiles/{id}/load` und `/unload` brauchen für den Normalfall keinen JSON-Body. Ein zusätzliches `model` im Body muss mit der ID im Pfad übereinstimmen. Die Parameter, Antwortfelder und Fehlercodes für temporäre Werte und Profiländerungen sind in [Profilinformationen und Kontextwahl](PROFILE-CONTEXT-API.md) dokumentiert.

## Gezielte Reasoning-Prüfung

Ab NMS 1.0.16 meldet `GET /v1/server` die Unterstützung unter `capabilities.reasoningVerification`. Der Agent liest beim Öffnen von `/model` den Katalog. Sobald der Benutzer ein Profil bestätigt, kann der Agent den folgenden Auftrag senden. Ist das Profil entladen und der Slot frei, beginnt der Ladevorgang sofort.

```http
POST /v1/profiles/gemma-4-26b-a4b-it-ud-iq3_s/load
Content-Type: application/json

{"verifyReasoning":true}
```

Das Laden bleibt ein zusammenhängender Vorgang pro GPU-Slot. Ist der bisherige Worker frei, kann NMS ihn automatisch entladen und das gewählte Profil laden. Ist er belegt, liefert NMS HTTP 503 mit `model_switch_busy` und `error.request_id`. Ein gesonderter Entladeaufruf ist unnötig. `verifyReasoning` akzeptiert einen booleschen Wert. Zusammen mit `contextTokens` oder `overrides` ergibt `true` HTTP 400, damit der Nachweis zum gespeicherten Profil passt.

Nach erfolgreichem Laden antwortet NMS mit HTTP 200, `success: true` und `reasoningVerification`. Bei einem schon geladenen Profil wird der Worker weiterverwendet. Ohne `verifyReasoning: true` hat die Ladeantwort weiterhin die bisherige Form. Ein gültiger Nachweis ergibt sofort `state: "complete"` und `reused: true`. Die Prüfung verwendet dieselbe Berechtigung wie das reguläre Laden. Eine Instanz ohne verwalteten Worker antwortet auf `verifyReasoning: true` mit HTTP 501 und `reasoning_verification_unavailable`.

`GET /v1/profiles/{id}/load-status` meldet `reasoningVerification` separat von `state` und `phase` des Modells. Die Antwort gilt für die aktuelle Profilidentität. Bei parallelen Aufrufen für dasselbe Profil kann der Client dieselbe `reasoningVerification.request_id` erhalten. Der Header `X-Request-ID` bleibt je HTTP-Anfrage eindeutig.

| `reasoningVerification.state` | Bedeutung |
| --- | --- |
| `waiting` | Auftrag erfasst. Der GPU-Slot ist noch nicht frei oder eine laufende Anfrage hatte Vorrang. |
| `checking` | NMS prüft die tatsächliche Modellausgabe. |
| `complete` | Die Prüfung ist beendet. Für einen gültigen Nachweis liefert `GET /v1/models/{id}` das Ergebnis mit `nmsReasoningSource: "runtime_probe"`. |
| `failed` | `error.code`, `error.message` und `error.request_id` sind verfügbar. Die Nachprüfung hat ein Zeitlimit von 60 Sekunden. |

Strata nutzt denselben Ladepfad. Mit `verifyReasoning: true` prüft NMS am geladenen Modell, ob sich Reasoning gezielt ein- und ausschalten lässt. Bei qualifizierten Qwen4-Profilen prüft NMS zusätzlich `low` und `xhigh`, unter Strata Control 0.1.97 bis 0.1.100 auch `medium`. Qwen4 behandelt `medium` wie `high`. Nur beobachtete Optionen erscheinen unter `capabilities.reasoning`. Bei einem uneindeutigen Ergebnis meldet die Prüfung `outcome: "inconclusive"`. NMS speichert den Strata-Nachweis pro Profil und verwirft ihn bei einer Änderung der geprüften Profilkonfiguration, Modelldateien, Chatvorlage oder Laufzeit. In der App startet **Meine Modelle → Reasoning prüfen** die Prüfung.

Prüffehler verwenden `reasoning_verification_timeout`, `reasoning_verification_target_changed`, `reasoning_verification_inconclusive`, `reasoning_verification_unavailable`, `reasoning_verification_cache_protected` oder `reasoning_verification_failed`. Das Laden kann dabei bereits erfolgreich abgeschlossen sein. Ein gültiger Nachweis bleibt nach Entladen und Neustart erhalten, solange Modelldatei und Chatvorlage zusammenpassen.

1.0.15-Clients können den normalen Ladeablauf weiter nutzen. Ein Client, der die gezielte Prüfung benötigt, sollte vorher `capabilities.reasoningVerification` prüfen. Früher aus der Chatvorlage geschätzte Stufen fehlen in der neuen Version bis zum ersten gültigen Nachweis.

Ab 1.0.17 unterbrechen reine Statusabfragen auf `/props` und `/slots` mit `autoload=false` die Prüfung nicht mehr. Ein bereits bestätigtes `capabilities.reasoning: false` wird beim Laden sofort wiederverwendet. Eine eindeutige Negativmeldung der laufenden Backend-Konfiguration kann die Prüfung ohne Generierung abschließen. Fehlen eindeutige Angaben, prüft NMS die tatsächlich gerenderte Eingabe und Ausgabe oder meldet ein offenes Ergebnis. Hugging-Face-Angaben aus dem Modellkatalog fließen nicht in `capabilities.reasoning` ein.

## Zugriff und Fehler

- Bei aktivem Schlüsselmodus wird `Authorization: Bearer <Schlüssel>` erwartet. Reguläre Modellaufrufe und Verwaltungsberechtigungen bleiben getrennt. Profilverwaltung und temporäre Überschreibungen behalten ihre HTTPS- und Schlüsselprüfungen.
- HTTP und HTTPS veröffentlichen denselben Modellkatalog. HTTPS nutzt weiterhin das NMS-Zertifikat. LAN-Erkennung und der Prompt-Cache-Header `X-NMS-Cache-Session` behalten ihr bisheriges Format.
- Antworten enthalten `X-Request-ID`. Eine gültige UUID aus `X-Correlation-ID` ordnet zusammengehörige Anfragen zu. Fehler enthalten den stabilen `error.code` und `error.request_id`. Ein SSE-Fehler endet ohne erfolgreiches `[DONE]`. Ausführliche Anfragedetails sind in der Windows-App anhand der Anfrage-ID auffindbar.
- Ab 1.0.23 umfasst die Suche in der Windows-App laufende Logs und vorhandene Archive. Aufbewahrung, Speichergrenze und Löschen der Archive werden unter **Einstellungen → Protokolle** verwaltet. Die Aufbewahrungsregeln haben keinen Einfluss auf den Prompt-Cache.
