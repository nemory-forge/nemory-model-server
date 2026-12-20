# Contributing / Mitmachen

## Deutsch

Hast du einen Fehler gefunden oder eine Idee? Eröffne gern ein [Issue](https://github.com/nemory-forge/nemory-model-server/issues/new). Bei einem Fehler helfen die App-Version und eine kurze Beschreibung, wie er sich reproduzieren lässt.

Für API-Fehler kannst du die Anfrage-ID und die bereinigten Anfragedetails aus **Monitoring → Anfragen & Logs** angeben. Entferne vor dem Veröffentlichen API-Schlüssel, private Netzwerkadressen, Benutzerpfade und Chat-Inhalte aus Logs und Screenshots.

Wenn du schon eine Korrektur oder Verbesserung hast, freuen wir uns über einen [Pull Request](https://github.com/nemory-forge/nemory-model-server/pulls). Schreib kurz dazu, was du geändert und wie du es getestet hast.

## English

Found a bug or have an idea? Feel free to open an [issue](https://github.com/nemory-forge/nemory-model-server/issues/new). For a bug, please include the app version and a short description of how to reproduce it.

For API errors, include the request ID and redacted request details from **Monitoring → Requests & logs**. Remove API keys, private network addresses, user paths, and chat contents from logs and screenshots before posting.

If you already have a fix or improvement, we'd welcome a [pull request](https://github.com/nemory-forge/nemory-model-server/pulls). Briefly describe what you changed and how you tested it.

## GPU testing / GPU-Tests

Windows acceptance tests have covered one NVIDIA card and one AMD iGPU in single-GPU, separate-model, and shared-model modes. Results with pairs of dedicated GPUs or larger setups are welcome. In separate mode, load one profile per GPU, send parallel requests through the same API, and check the returned model IDs and GPU assignments. In shared mode, check that the memory breakdown includes the selected devices. Use the load preflight to check profiles with high memory requirements. Include the app version, GPU models, drivers, llama.cpp builds, and available system RAM.

Die Windows-Abnahme umfasst eine NVIDIA-Karte und eine AMD-iGPU im Einzelbetrieb, mit getrennten Modellen und mit einem verteilten Modell. Testergebnisse mit zwei dedizierten Karten oder größeren Konfigurationen sind willkommen. Lade im getrennten Betrieb je ein Profil pro GPU, sende parallele Anfragen über dieselbe API und prüfe Modell-IDs und GPU-Zuordnung. Prüfe im gemeinsamen Betrieb, ob die Speicherübersicht die beteiligten Geräte erfasst. Nutze bei hohem Speicherbedarf die Ladevorprüfung. Gib App-Version, GPUs, Treiber, llama.cpp-Builds und verfügbaren Arbeitsspeicher an.
