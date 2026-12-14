# Nemory Model Server

Nemory Model Server is a Windows desktop app for running local models with llama.cpp or Strata. It serves models to Nemory, the Pi coding agent, and other OpenAI-compatible clients.

- Start, stop, and restart the server. Monitor generation speed, live GPU status, per-model memory placement, and API activity.
- Import existing GGUF or Strata files or download models from the Hugging Face catalog.
- Configure model profiles with separate API model IDs, context sizes, and GPU and memory settings.
- Use the local HTTP or HTTPS API. Private LAN access and API keys are configurable. LAN endpoints are discoverable via DNS-SD.
- Export the public HTTPS certificate for certificate verification on a client such as Nemory.
- Search API activity by request ID and limit how long log archives stay on disk.

Chat, streaming, tool calls, reasoning, and structured output depend on the selected model, its template, and the installed runtime. The client executes tools.

![Nemory Model Server on Windows with a Qwen4 Strata model loaded](docs/images/nms-server-overview.jpg)

| Live monitoring | Model catalog |
| --- | --- |
| [![Monitoring view showing GPU and system memory used by Strata](docs/images/nms-strata-monitoring.jpg)](docs/images/nms-strata-monitoring.jpg) | [![Qwen4 GSQ-RCO package with its required n-Gram file](docs/images/nms-model-catalog.jpg)](docs/images/nms-model-catalog.jpg) |

## Getting started

1. Download the Windows x64 installer from [GitHub Releases](https://github.com/nemory-forge/nemory-model-server/releases) and select separate folders for server data and models in the first-run wizard.
2. In **Settings → Runtime updates**, install CUDA for NVIDIA or Vulkan for compatible adapters. Under **Graphics devices for the model server**, configure up to five GPUs. In **Overview**, select **One GPU**, **One model per GPU**, or **One model across GPUs**. Sharing one model requires a common runtime across the selected devices. All modes use the same client API address.
3. Add a local model under **My Models** or download a package from the **Model Catalog**. The catalog saves each package under the configured model folder by publisher and repository. Downloads are verified before the completed files are made available. Start the server and select the profile you want to use.
4. Copy the base URL ending in `/v1` from **API & access** into the client. For HTTPS, import the exported public certificate into that client. If API keys are enabled, configure a bearer key in the client.

The app and installer support English and German. The app includes the manual, also available in [English](app/ANLEITUNG.en.html) and [German](app/ANLEITUNG.html).

Install Strata under **Settings → Runtime updates** to run a compatible model on one NVIDIA GPU via the same NMS API. Select **Check for Strata** on a local model or request a Strata profile in the catalog. See [Strata setup and supported features](docs/strata-integration.md).

Open **Monitoring → Live** for prompt and output speeds, model memory, context usage, and cache totals since the model loaded. **Requests & logs** lets you inspect individual requests.

For Qwen4 GGUF packages with external n-gram weights, Vision is optional. NMS verifies the selected PLE table when setting up the profile. Orca-RCO IQ3_XXS with the published Q8_0 PLE table can use llama.cpp or Strata's custom GGUF import on NVIDIA CUDA (Qwen4 engine 0.1.79 or later). Drafting and Loop are unavailable for this Strata profile. If setup is pending after the files have been verified, retry with the existing files or select **Set up with llama.cpp** for a GGUF package.

## Connecting Pi

Use the NMS HTTPS address, the exported public certificate, and a named API key. Set the profile ID from **My Models** as the model ID in Pi. Pi uses the same NMS Chat Completions endpoint for llama.cpp and Strata profiles.

[Pi setup in English and German](docs/pi-client.md)

## Connecting Nemory

Discover LAN endpoints via `_nemory-nms._tcp.local.`, then request `GET /v1/server` and `GET /v1/models` on the selected HTTP or HTTPS origin. Use the configured certificate trust and bearer key as applicable. Server information includes GPU assignments and `capabilities.schemaVersion`. In schema version 1, `capabilities.promptCache` advertises the `X-NMS-Cache-Session` header with chat scope when supported. Each entry in `/v1/models` can include `nmsPromptCacheEnabled` to indicate whether disk saving is configured for that profile. Missing fields on an older server mean the feature is unreported.

For each saved chat, generate a random UUID and send that same header value with every chat request. Generate a fresh value for a new chat. Keep sending the conversation history as usual. NMS can reuse a compatible saved prompt prefix when the model is loaded again.

## Model profile metadata

`GET /v1/models` lists profile IDs and their load states. The catalog reads the effective profile preset, the bounded GGUF header, and any matching download manifest. `limits.contextTokens` is the configured context. `limits.maxOutputTokens` is a separate configured output limit. The saved source revision and GGUF quantization are optional.

Confirmed profile capabilities are available in the catalog while the model is unloaded. NMS matches most records to the profile, model files, template and llama.cpp build and backend. Practical reasoning results are tied to the model files and chat template, so they can be reused after a runtime or GPU change. A client can request a reasoning check with `verifyReasoning: true` when loading a user-selected profile. Unknown capabilities are omitted.

Advanced users can record independently verified profile capabilities in the local `config/model-api-metadata.json` file. Use the bundled Node runtime from the server directory to obtain the runtime-specific fingerprint. Replace the ID, backend build, and GPU backend with the verified values.

```powershell
.\runtime\node.exe .\profile-metadata.cjs --fingerprint .\config\models-gpu-1.ini verified-profile BACKEND_BUILD cuda
```

Record only values you have verified. This example represents a profile that accepts a Boolean reasoning switch and enables it by default.

```json
{
  "schemaVersion": 1,
  "profiles": {
    "verified-profile": {
      "fingerprint": "<64-character fingerprint returned above>",
      "type": "llm",
      "modalities": { "input": ["text"], "output": ["text"] },
      "capabilities": {
        "streaming": true,
        "reasoning": {
          "parameter": "chat_template_kwargs.enable_thinking",
          "options": [false, true],
          "default": true
        }
      }
    }
  }
}
```

Use the profile ID in lowercase as the key. `reasoning_effort` takes the confirmed string options and their default. Use `reasoning: false` only when lack of support has been verified. Reverify a changed profile before issuing a new fingerprint.

See the [profile and context API](docs/PROFILE-CONTEXT-API.md) for context limits, delegated profile editing, load overrides, memory preflight, and prompt cache controls.

## Request diagnostics

Each HTTP response has a server-generated UUID in `X-Request-ID`. Send an optional UUID in `X-Correlation-ID` to link related requests in **Monitoring → Requests & logs**. Use a separate value for `X-NMS-Cache-Session`. The app can search active and archived logs by full request ID.

`GET /v1/server` reports the running NMS gateway's SemVer as `version` and the associated Windows app build as `appVersion` when available. `software` and `build` identify the llama.cpp backend. Use `capabilities.apiDiagnostics.requestIdHeader`, `correlationIdHeader`, and `errorRequestIdPath` to discover the diagnostic contract. Older servers may omit these values.

A JSON error contains the stable `error.code` and the same UUID in `error.request_id`. If an SSE response has already started, a backend error is sent as `event: error` with that JSON error in its `data` field, when the connection is still open. A failed stream omits the successful `[DONE]` marker. The desktop activity details show the HTTP status separately from the stream outcome.

**Settings → Logs** shows disk usage for active logs and archives. Since 1.0.23, active logs rotate at 32 MiB. By default, archives are kept for up to 30 days and 500 MiB in total. You can adjust both limits or delete archives after confirming. Active logs remain available when archives are deleted.

## GPU and memory

The API routes requests by model ID. Loading checks include the RAM used by integrated GPUs and leave the configured reserve for Windows. Hardware recommendations use the selected devices and model profile. The optional `mmap` setting reads weights from their existing GGUF file. The context and compute buffers still need RAM or VRAM.

**Monitoring → Live → Model memory** shows the available memory figures for each loaded model. For llama.cpp, **Memory details** can show weights, context and compute buffers per device, plus prompt-cache limits and saved cache size. A model shared across GPUs has one bar with a segment for each reported device. For Strata, NMS shows measured process VRAM and RAM. Expert and cache details depend on what the engine reports. File mapping and on-demand SSD reads are shown separately when reported.

The tested hardware combination is one NVIDIA card and an AMD integrated GPU. Testing on pairs of dedicated cards is welcome. See the [hardware checks](CONTRIBUTING.md#gpu-testing--gpu-tests).

## Releases

Download installers from [GitHub Releases](https://github.com/nemory-forge/nemory-model-server/releases). See the [release notes](docs/releases/) in English and German.

The app checks GitHub Releases for signed updates starting with version 1.0.21. The same Windows installer is used for fresh installations and updates. To move from 1.0.20 or earlier, run the signed installer once over the existing installation. For an offline upgrade, keep the matching `.exe.sig` beside the installer.

## Development

The UI uses React, TypeScript, and Vite. Tauri 2 and Rust handle the Windows desktop integration. A Node.js gateway serves the local and LAN API and forwards requests to the selected runtime. The standalone Rust helper announces LAN endpoints via mDNS.

See [Windows development and packaging](docs/BUILD.md) for prerequisites, tests, and how to build the installer.

See the [API paths and model fields](docs/API.md) for the network interface.

## Contributing

Ideas, bug reports, and improvements are welcome. See [how to contribute in English or German](CONTRIBUTING.md).

## License

Nemory Model Server is available under the [MIT License](LICENSE). The [third-party notices](docs/THIRD_PARTY.md) cover bundled dependencies, separately downloaded runtimes such as Strata and llama.cpp, and model packages.
