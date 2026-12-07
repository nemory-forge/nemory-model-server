# Contributing / Mitmachen

## Deutsch

Hast du einen Fehler gefunden oder eine Idee? Eröffne gern ein [Issue](https://github.com/nemory-forge/nemory-model-server/issues/new). Bei einem Fehler helfen die App-Version und eine kurze Beschreibung, wie er sich reproduzieren lässt.

Wenn du schon eine Korrektur oder Verbesserung hast, freuen wir uns über einen [Pull Request](https://github.com/nemory-forge/nemory-model-server/pulls). Schreib kurz dazu, was du geändert und wie du es getestet hast.

## English

Found a bug or have an idea? Feel free to open an [issue](https://github.com/nemory-forge/nemory-model-server/issues/new). For a bug, please include the app version and a short description of how to reproduce it.

If you already have a fix or improvement, we'd welcome a [pull request](https://github.com/nemory-forge/nemory-model-server/pulls). Briefly describe what you changed and how you tested it.

## GPU testing / GPU-Tests

The 0.1.19 hardware tests used one NVIDIA card and an AMD iGPU. We'd welcome results for two dedicated cards, including NVIDIA + AMD, dual NVIDIA, and dual AMD. Load one profile per GPU, send parallel requests through the same API, and check the returned model IDs and GPU assignments. If possible, try loading a second profile whose estimated requirement exceeds available RAM and report whether the first profile remains available. Include the app version, GPU models, drivers, llama.cpp runtime builds, and available system RAM.

Die Hardwaretests für 0.1.19 liefen mit einer NVIDIA-Karte und einer AMD-iGPU. Testergebnisse mit zwei dedizierten Karten sind willkommen, auch mit NVIDIA + AMD, zweimal NVIDIA oder zweimal AMD. Lade je ein Profil pro GPU, sende parallele Anfragen über dieselbe API und prüfe die Modell-IDs und GPU-Zuordnungen. Prüfe nach Möglichkeit auch, ob bei zu wenig freiem RAM das geladene Profil verfügbar bleibt. Gib App-Version, GPUs, Treiber, llama.cpp-Builds und den verfügbaren Arbeitsspeicher an.
