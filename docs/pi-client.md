# Connect Pi to Nemory Model Server

[English](#english) · [Deutsch](#deutsch) · [Example configuration](#example-configuration)

## English

1. Start Nemory Model Server. Copy the exact API model ID of a suitable llama.cpp or Strata profile from **My Models**.
2. Under **API & Access**, copy the HTTPS base URL ending in `/v1`, create a named API key for Pi, and export the public HTTPS certificate. Verify its SHA-256 fingerprint against the value shown by NMS. The URL's host must match the certificate.
3. Add the [example provider](#example-configuration) to `~/.pi/agent/models.json`. Merge it into the existing `providers` object if you already use Pi. Use the actual NMS URL and profile ID. Set `contextWindow` to the context available to this profile. If the runtime chooses a context at load time, check the active value in NMS or read `limits.activeContextTokens` from `GET /v1/models/{id}` when available. `maxTokens` caps Pi's output request separately and must fit within the remaining context and any server limit.
4. In the PowerShell window where you will run Pi, [load the API key and certificate](#start-pi-from-powershell). Start `pi`, open `/model`, and choose the profile under `nms`. Use `pi --list-models nms` to check availability. If the model is missing, verify that Pi was started with the API key available. For a TLS error, check the PEM path and the hostname or IP address in the certificate.

Pi uses the context limits you enter in its provider configuration. NMS also offers a [profile token preflight](PROFILE-CONTEXT-API.md#tokenprüfung-und-fähigkeitsangaben) for clients that call it before generation.

## Deutsch

1. Starte Nemory Model Server. Kopiere unter **Meine Modelle** die genaue API-Modell-ID eines passenden llama.cpp- oder Strata-Profils.
2. Kopiere unter **API & Zugang** die HTTPS-Basisadresse mit `/v1`, erstelle einen benannten API-Schlüssel für Pi und exportiere das öffentliche HTTPS-Zertifikat. Gleiche dessen SHA-256-Fingerabdruck mit dem in NMS angezeigten Wert ab. Der Host in der Adresse muss im Zertifikat stehen.
3. Ergänze den [Beispielanbieter](#example-configuration) in `~/.pi/agent/models.json`. Wenn du Pi bereits nutzt, füge ihn zum vorhandenen Objekt `providers` hinzu. Trage die tatsächliche NMS-Adresse und Profil-ID ein. `contextWindow` entspricht dem verfügbaren Profilkontext. Wählt die Laufzeit den Kontext erst beim Laden, lies den aktiven Wert in NMS ab oder frage `limits.activeContextTokens` über `GET /v1/models/{id}` ab, sofern vorhanden. `maxTokens` begrenzt die von Pi angeforderte Ausgabe separat. Sie muss in den verbleibenden Kontext und in ein gegebenenfalls gesetztes Serverlimit passen.
4. [Lade API-Schlüssel und Zertifikat](#start-pi-from-powershell) in das PowerShell-Fenster, in dem Pi laufen soll. Starte `pi`, öffne `/model` und wähle das Profil unter `nms`. Mit `pi --list-models nms` prüfst du, ob es verfügbar ist. Fehlt es, prüfe, ob der Schlüssel beim Pi-Start verfügbar war. Bei einem TLS-Fehler prüfe den PEM-Pfad und den Hostnamen oder die IP-Adresse im Zertifikat.

Pi verwendet die Kontextgrenzen aus seiner Anbieterkonfiguration. Die [NMS-Tokenprüfung](PROFILE-CONTEXT-API.md#tokenprüfung-und-fähigkeitsangaben) steht Clients zur Verfügung, die sie vor der Generierung aufrufen.

## Example configuration

```json
{
  "providers": {
    "nms": {
      "baseUrl": "https://127.0.0.1:11112/v1",
      "api": "openai-completions",
      "apiKey": "$NMS_PI_API_KEY",
      "authHeader": true,
      "compat": {
        "supportsDeveloperRole": false,
        "supportsReasoningEffort": false,
        "supportsStore": false,
        "maxTokensField": "max_tokens"
      },
      "models": [
        {
          "id": "your-nms-profile-id",
          "name": "My Nemory model",
          "input": ["text"],
          "contextWindow": 32768,
          "maxTokens": 8192
        }
      ]
    }
  }
}
```

The URL is an example for Pi running on the same PC. Use the advertised HTTPS address for Pi on another device. The example uses text input. Declare image input and reasoning only if they work with the selected profile and API settings.

Die Beispieladresse gilt für Pi auf demselben PC. Verwende von einem anderen Gerät aus die in NMS angezeigte HTTPS-Adresse. Das Beispiel nimmt Text entgegen. Ergänze Bildeingabe und Reasoning nur, wenn sie mit dem gewählten Profil und den API-Einstellungen funktionieren.

## Start Pi from PowerShell

```powershell
$certificatePath = Read-Host 'Path to the exported public NMS certificate (PEM)'
$env:NODE_EXTRA_CA_CERTS = (Resolve-Path -LiteralPath $certificatePath -ErrorAction Stop).Path
$secureKey = Read-Host 'NMS API key for Pi' -AsSecureString
$env:NMS_PI_API_KEY = [pscredential]::new('nms', $secureKey).GetNetworkCredential().Password
try {
    pi
} finally {
    Remove-Item Env:NMS_PI_API_KEY
}
```

Node reads `NODE_EXTRA_CA_CERTS` when Pi starts. Use the exported public PEM, keep certificate verification enabled, and keep the API key out of `models.json` and shell history. If NMS renews its certificate, export and verify the replacement before starting Pi again.

Node liest `NODE_EXTRA_CA_CERTS` beim Start von Pi. Verwende die exportierte öffentliche PEM-Datei mit aktiver Zertifikatsprüfung. Halte den API-Schlüssel aus `models.json` und der Befehlschronik heraus. Wenn NMS das Zertifikat erneuert, exportiere und prüfe das neue Zertifikat vor dem nächsten Pi-Start.

[Pi model configuration reference](https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/models-configuration.md) · [NMS API](API.md)
