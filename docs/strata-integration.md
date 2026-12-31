# Strata in Nemory Model Server

Nemory Model Server unterstützt vorbereitete Strata-Profile auf Windows mit einer einzelnen NVIDIA-GPU und dem verwalteten NMS-Gateway. Ein Modell kann als llama.cpp-Profil und als Strata-Profil geführt werden. Die Auswahl der Laufzeit und Stratas Überschreibungen sind je Profil gespeichert.

## Installation und Updates

Öffne **Einstellungen → Laufzeiten & Updates → Auf Updates prüfen** und wähle in der Strata-Zeile **Strata installieren**, **Strata aktualisieren** oder **Strata reparieren**, je nach Status. NMS fragt die signierte Strata-Release-Quelle ab und aktiviert eine Version erst nach Prüfung des Feeds, der Größen und Prüfsummen sowie der Engine-Dateilisten. Die Verwaltung umfasst Strata Control, die allgemeine Strata-CUDA-Engine und die Qwen4-CUDA-Engine. Für Muse Glimmer installiert NMS zusätzlich die Glimmer-Engine, sofern ein geprüftes Windows-Paket zur GPU und zum Treiber passt.

Die Strata-Zeile zeigt den installierten Paketstand und die Version jeder Komponente. Bei einem verfügbaren Update steht die angebotene Version neben der betroffenen Komponente.

Unter dem NMS-Serverordner erwartet das Gateway:

- Strata Control und die von NMS installierten NVIDIA-CUDA-Engines in versionierten Ordnern unter `strata/managed`
- einen Zeiger auf die aktive, vollständig geprüfte Installation in `strata/nms-strata-active.json`
- eine von Strata Control erzeugte JSON-Konfiguration je Strata-Profil unter `strata/profiles` und gegebenenfalls vorbereitete Dateien unter `strata/prepared`

NMS startet seinen eigenen lokalen Strata-Prozess erst beim Laden eines Strata-Profils. Externe Strata-Installationen werden dabei nicht übernommen. Die Strata-Startkonfiguration wird aus dem vorbereiteten Profil und seinen NMS-Überschreibungen erzeugt. Die ursprüngliche Profildatei und die Modelldateien bleiben erhalten. NMS verwaltet den API-Schlüssel, Port und Prozess. Strata erhält keine öffentliche Schnittstelle.

NMS lädt Strata bei Bedarf separat vom Windows-Installer herunter. Die [Drittanbieterhinweise](THIRD_PARTY.md#strata) enthalten den MIT-Lizenzhinweis und die Verweise auf Bedingungen für weitere Komponenten und Modellpakete.

## Modelleinstellungen

In den **Modelleinstellungen** eines Strata-Profils lassen sich Kontext, Parallelität, Vision, KV-Format, Expert-Cache, Prefill, Speicherreserven und der Drafting-Modus einstellen. Bei geeigneten Qwen4-Profilen gibt es eine RAM-/VRAM-Schätzung, eine automatische Kontextwahl beim Laden und die Wahl des Vision-Geräts. Die eingestellte Kontextgröße dient bei aktiver Automatik als Obergrenze. Die Vorschau arbeitet mit dem aktuell freien Speicher. Beim Laden wird der freie Speicher erneut ermittelt.

Für kompatible Qwen4-Profile lädt NMS fehlende DFlash2-Gewichte beim Speichern herunter und prüft deren SHA-256-Summe. DFlash2 verwendet einen Anfrageplatz und schaltet Strata Loop aus. Die Zahl der Draft-Schritte und das Mindestvertrauen lassen sich pro Profil einstellen.

Die Suche liest das Register aus der installierten Strata-Control-Version und bietet dokumentierte, für CUDA oder die CPU relevante Einstellungen an. Ein Treffer im Register belegt keine Unterstützung durch die gewählte Modell- und Engine-Kombination. Die Startkonfiguration aus Strata Control bestimmt die Modell- und Hardwarebasis.

## Modellpakete und lokale Dateien

Im **Modellkatalog** findet der Formatfilter „Strata“ entsprechend gekennzeichnete Repositories. Mit der vollständigen Repository-ID öffnet NMS auch Pakete ohne Format-Tag. Bei der Paketwahl lässt sich ein Strata-Profil anfordern. Unter **Meine Modelle** prüft **Für Strata prüfen** vorhandene Dateien mit Strata Controls lesendem Importplan. **Strata-Profil einrichten** bereitet ein passendes Paket ohne Modellstart vor.

Bei den unterstützten ISTA-GSQ-RCO-Varianten enthält das Katalogpaket eine Hauptdatei und eine geprüfte PLE-Tabelle. Sind Q8 und BF16 verfügbar, lässt sich die Tabelle unter **Dateien und Optionen** auswählen. Q8 ist bei diesen Paketen vorausgewählt. Beim lokalen Import erkennt NMS die passende Tabelle auch unter Stratas Q6-Dateinamen. Die Einrichtung als Strata-Profil setzt Unterstützung durch Strata Control und die installierte Engine voraus.

Bei ISTA-Einzeldownloads richtet NMS das Profil ein, sobald die verifizierte Hauptdatei und eine verifizierte n-Gram-Tabelle derselben Repository-Revision vorliegen. Eine einzeln geladene Vision-Datei lässt sich anschließend im Modellprofil zuordnen.

Für Qwen4-GGUFs mit ausgelagerter PLE-Tabelle liest NMS im Modellkatalog die GGUF-Köpfe aus derselben Hugging-Face-Revision. Es prüft die Tensorgröße und bei zweiteiligen Modellen zusätzlich die Kennung des zweiten Teils. Im Detailbereich lassen sich die bestätigten Tabellen auswählen. Bei einer mehrdeutigen Zuordnung zeigt der Katalog einen Hinweis zum manuellen Import. Für lokale Modelle prüft NMS die Tabellen im Modellordner und seinen PLE-Unterordnern. Der Vision-Projektor bleibt optional.

Für Orca-RCO IQ3_XXS mit der veröffentlichten Q8_0-PLE-Tabelle nutzt NMS bei Bedarf Stratas Import für eigene GGUF-Dateien. Dafür muss die Qwen4-Engine ab 0.1.79 unter NVIDIA CUDA installiert sein. Vorausraten und Loop sind für dieses Strata-Profil deaktiviert. Bei anderen Varianten prüft Strata Control, welche Dateien es übernehmen kann.

Für Muse Glimmer prüft NMS bei Bedarf auch das Ergebnis von Stratas Modellscan. Die Hauptdatei des erkannten Pakets muss genau der gewählten Datei entsprechen. Eine vorhandene GGUF-Datei kann nach dem Laufzeit-Update erneut eingerichtet werden. Ob weitere Varianten oder Zusatzdateien unterstützt werden, hängt von der installierten Glimmer-Engine und Strata Control ab.

Steht ein vollständig geprüftes Paket in **Downloads** auf **Einrichtung ausstehend**, wähle **Einrichtung erneut versuchen**. NMS prüft und verwendet die vorhandenen Dateien. Bei einem GGUF-Paket, das für Strata heruntergeladen wurde, steht auch **Mit llama.cpp einrichten** bereit. Das Profil lässt sich danach in **Meine Modelle** öffnen.

## API und Clients

Über die bestehende NMS-Adresse und den NMS-API-Schlüssel laufen Chat Completions, zustandslose Responses und Anthropic Messages einschließlich deren Tokenzählung. `GET /v1/models` führt die Operationen unter `nmsOperations` am Profil auf. Mit **Meine Modelle → Reasoning prüfen** oder dem Ladeparameter `verifyReasoning: true` prüft NMS die tatsächlich beobachteten Reasoning-Optionen. Der Nachweis bleibt nach dem Entladen und Neustart erhalten, solange Profil, Modell, Chatvorlage und Laufzeit unverändert sind. Embeddings und die NMS-Promptcache-Verwaltung sind für Strata-Profile als nicht verfügbar gekennzeichnet.

In Pi wählst du die NMS-Profil-ID des vorbereiteten Strata-Modells. Verwende als Basisadresse die NMS-HTTPS-Adresse mit `/v1`. Das Kontextfenster, die RAM-Reserve und den Modus fürs Vorausraten stellst du in NMS am Profil ein. Die [Pi-Anleitung](pi-client.md#deutsch) zeigt, wie du den Profilkontext im Client einträgst.

### Tokenprüfung für Text-Chats

Die gemeinsame NMS-Route `POST /v1/profiles/{id}/token-preflight` zählt die Eingabetokens eines geplanten Text-Chats einschließlich Werkzeug-Replay und Reasoning-Optionen. Sie meldet das aktive Kontextfenster und den Restplatz für die Ausgabe. Die Prüfung startet keine Inferenz. [API-Vertrag](PROFILE-CONTEXT-API.md#tokenprüfung-und-fähigkeitsangaben)

Lade ein kompatibles Qwen4-Profil mit einem geprüften Strata-Control-Build. `GET /v1/models` muss für genau dieses Profil `nmsOperations.exactTokenPreflight: true` zurückgeben. Mit Strata Control 0.1.97 bis 0.1.100 kann NMS zusätzlich `medium` prüfen und für Responses melden. Qwen4 behandelt diese Stufe wie `high`. Die Pi-Einrichtung verwendet weiterhin die reguläre Chat-Completions-Route. [Pi-Einrichtung](pi-client.md#deutsch)

Im lokalen Windows-Test mit Strata Control 0.1.100 und Qwen4 Orca IQ3_XXS stimmte die NMS-Zählung bei 8.192 aktiven Kontexttokens mit den gemeldeten Eingabetokens der Generierung überein. Der Test umfasste den Werkzeugaufruf und das anschließende Werkzeug-Replay mit `reasoning_effort` auf `none`, `medium` und `high`.

## Monitoring

Unter **Monitoring → Live** stehen der Modellstatus, gemeldete Prompt- und Ausgaberaten sowie der Kontextfüllstand. Der Prompt-Cache zeigt die gemeldete Wiederverwendung des geladenen Profils. **Monitoring → Anfragen** zeigt laufende Vorgänge und bis zu zehn beendete Anfragen. **Anfragen & Logs** enthält die Anfragedetails und die Suche per Anfrage-ID.

Im Modellspeicher zeigt NMS den gemessenen VRAM und physischen RAM des Strata-Prozesses. Aufgeschlüsselte Cache- und Expertenwerte hängen von der installierten Engine ab. Dateizugriffe beziehen sich auf die letzte gemeldete Anfrage. Bei mehreren GPUs zeigt der Systemstatus jede erkannte Karte. Die llama.cpp-Profile können je nach GPU-Betriebsmodus getrennt oder gemeinsam auf mehreren GPUs laufen.
