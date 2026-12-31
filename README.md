# Nemory Model Server

Nemory Model Server is a Windows desktop app for downloading, configuring, and running local models with llama.cpp or Strata. Connect from the same PC or a private network through a single API address.

[Download the latest Windows x64 release](https://github.com/nemory-forge/nemory-model-server/releases/latest) · [English manual](app/ANLEITUNG.en.html) · [Deutsches Handbuch](app/ANLEITUNG.html)

- Import existing model files or download packages with their matching companion files from Hugging Face.
- Configure model profiles with their own API IDs, context sizes, and GPU and memory settings.
- Monitor prompt processing, generation speed, GPU usage, model memory, and requests in the desktop app.
- Connect over HTTP or HTTPS with optional API keys and private LAN discovery.

The API supports OpenAI-compatible Chat Completions and Responses, as well as Anthropic-compatible Messages. Streaming, tool calls, reasoning, and structured output depend on the selected profile and runtime. The client executes tools.

Screenshots from Nemory Model Server 1.0.30 on Windows.

![Nemory Model Server overview showing a loaded Qwen4 Strata profile](docs/images/nms-server-overview.jpg)

| Live monitoring | Model catalog |
| --- | --- |
| [![Live monitoring showing throughput, model memory, and cache usage for Strata](docs/images/nms-strata-monitoring.jpg)](docs/images/nms-strata-monitoring.jpg) | [![Qwen4 GSQ-RCO package showing the n-gram companion selector and optional Vision add-on](docs/images/nms-model-catalog.jpg)](docs/images/nms-model-catalog.jpg) |

## Getting started

1. Download the Windows x64 installer from [GitHub Releases](https://github.com/nemory-forge/nemory-model-server/releases) and select separate folders for server data and models in the first-run wizard.
2. In **Settings → Runtime updates**, install llama.cpp with CUDA or Vulkan for your GPU, or install Strata for compatible models on one NVIDIA GPU. The Strata row shows the installed versions and available updates for Control, the general engine, the Qwen4 engine, and the Muse Glimmer engine.
3. Add a local model under **My Models** or download a package from the **Model Catalog**. Start the server and load the profile you want to use, or select its API model ID in a client to request it.
4. Copy the base URL ending in `/v1` from **API & Access** into the client. For HTTPS, trust the exported public certificate on that client. If API keys are enabled, configure a bearer key. llama.cpp and Strata share the same NMS address.

The app, installer, and built-in manual support English and German.

## Model packages and downloads

The catalog stores files under `model folder/publisher/repository` and keeps the paths from the original repository. Partial files live on the model drive and use the `.nms-part` suffix until verification succeeds. **Downloads** distinguishes transfer, verification, and profile setup. You can resume or discard recovered partial files in **Downloads** and clear finished entries from the list without deleting the model.

The signed [package registry](registry/README.md) supplies runtime-specific file sets for known variants and can update independently of the app. **My Models** matches registered packages by file content, including manually renamed files. Use **Settings → Package registry and model storage** to update the register, consolidate verified duplicate downloads, or reclaim unreferenced storage.

For Strata, request a Strata profile in the catalog or select **Check for Strata** on a local model under **My Models**. Compatible Muse Glimmer packages use the separate Glimmer engine, which NMS installs through **Runtime updates** when a signed package matches the CUDA device and driver.

For Qwen4 GGUFs that require an external n-gram table (PLE), NMS checks the GGUF headers from the selected Hugging Face revision before offering matching tables under **Files and options**. Vision is optional. For supported ISTA packages downloaded file by file, NMS sets up one profile once the model and matching table have both been verified from the same revision. You can assign a downloaded Vision projector later in **My Models**.

If a verified package shows **Setup pending**, choose **Retry setup** in **Downloads** to use the files already on disk. For other packages, choose **Set up with llama.cpp** where the download offers that option. See the [Strata guide](docs/strata-integration.md) for Orca-RCO requirements and drafting limitations.

## Monitoring

Open **Monitoring → Live** for activity, prompt and output speeds, model memory, system status, and context usage for llama.cpp and Strata. **Requests** shows active operations, up to ten recent finished requests, and reported cache reuse totals. **Requests & logs** provides request details and log search by request ID.

## Connecting a client

Use the base URL from **API & Access** and the exact API model ID from **My Models**. A client on the LAN can discover NMS through `_nemory-nms._tcp.local.`. Use `GET /v1/server` for server capabilities and `GET /v1/models` for profiles and their load states.

For a complete example, see the [Pi coding agent setup](docs/pi-client.md) in English and German. Pi uses Chat Completions with both llama.cpp and Strata profiles.

### API capabilities

- **Reasoning.** Read the verified options for the selected profile from the model catalog. When using Responses, send `reasoning.effort` only for a value listed in `capabilities.reasoning.responsesEfforts`. Omit the field to use the profile default. [Responses reasoning](docs/API.md#reasoning-in-responses)
- **Chat token preflight.** For a loaded profile that advertises `nmsOperations.exactTokenPreflight`, send the planned text Chat Completions request to `POST /v1/profiles/{id}/token-preflight`. The response gives the input token count, active context window, and remaining space for output. This includes compatible Qwen4 profiles on verified Strata Control builds such as 0.1.100. [Token preflight API](docs/PROFILE-CONTEXT-API.md#tokenprüfung-und-fähigkeitsangaben)
- **Prompt cache.** When the server advertises `X-NMS-Cache-Session` under `capabilities.promptCache`, use one UUID per chat and send it with each request alongside the conversation history. The profile field `nmsPromptCacheEnabled` reports whether saving to disk is configured. [Profile management and cache](docs/API.md#profilverwaltung-und-cache)

See the [profile and context API](docs/PROFILE-CONTEXT-API.md) for model metadata, context limits, and advanced profile settings.

## Request diagnostics

Each HTTP response has a server-generated UUID in `X-Request-ID`. Send an optional UUID in `X-Correlation-ID` to link related requests in **Monitoring → Requests & logs**. Use a separate value for `X-NMS-Cache-Session`. The app can search active and archived logs by full request ID.

`GET /v1/server` reports the running NMS gateway's SemVer as `version` and the associated Windows app build as `appVersion` when available. `software` and `build` identify the llama.cpp backend. Use `capabilities.apiDiagnostics.requestIdHeader`, `correlationIdHeader`, and `errorRequestIdPath` to discover the diagnostic contract. Older servers may omit these values.

A JSON error contains the stable `error.code` and the same UUID in `error.request_id`. If an SSE response has already started, a backend error is sent as `event: error` with that JSON error in its `data` field, when the connection is still open. A failed stream omits the successful `[DONE]` marker. The desktop activity details show the HTTP status separately from the stream outcome.

**Settings → Logs** shows disk usage for active logs and archives. Since 1.0.23, active logs rotate at 32 MiB. By default, archives are kept for up to 30 days and 500 MiB in total. You can adjust both limits or delete archives after confirming. Active logs remain available when archives are deleted.

## GPU and memory

The API routes requests by model ID. With llama.cpp, NMS can configure up to five devices and run one model per GPU or share one model across GPUs using a common runtime. Loading checks include the RAM used by integrated GPUs and leave the configured reserve for Windows. Hardware recommendations use the selected devices and model profile. The optional `mmap` setting reads weights from their existing GGUF file. The context and compute buffers still need RAM or VRAM.

**Monitoring → Live → Model memory** shows the available memory figures for each loaded model. For llama.cpp, **Memory details** can show weights, context and compute buffers per device, plus prompt-cache limits and saved cache size. A model shared across GPUs has one bar with a segment for each reported device. For Strata, NMS shows measured process VRAM and RAM. Expert and cache details depend on what the engine reports. File mapping and on-demand SSD reads are shown separately when reported.

The tested hardware combination is one NVIDIA card and an AMD integrated GPU. Testing on pairs of dedicated cards is welcome. See the [hardware checks](CONTRIBUTING.md#gpu-testing--gpu-tests).

## Releases

Download installers and their matching release notes from [GitHub Releases](https://github.com/nemory-forge/nemory-model-server/releases). The repository keeps the [release notes](docs/releases/) in English and German. See the 1.0.38 notes in [English](docs/releases/notes-1.0.38.en.txt) and [German](docs/releases/notes-1.0.38.de.txt).

The app checks GitHub Releases for updates starting with version 1.0.21. Fresh installs and upgrades use the same Windows installer. To move from 1.0.20 or earlier, run the latest installer once over the existing installation. For an offline upgrade, keep the matching `.exe.sig` beside the installer. NMS uses that signature to verify the update package. Windows publisher trust is checked separately.

## Development

The UI uses React, TypeScript, and Vite. Tauri 2 and Rust handle the Windows desktop integration. A Node.js gateway serves the local and LAN API and forwards requests to the selected runtime. The standalone Rust helper announces LAN endpoints via mDNS.

See [Windows development and packaging](docs/BUILD.md) for prerequisites, tests, and how to build the installer.

See the [API paths and model fields](docs/API.md) for the network interface.

## Contributing

Ideas, bug reports, and improvements are welcome. See [how to contribute in English or German](CONTRIBUTING.md).

## License

Nemory Model Server is available under the [MIT License](LICENSE). The [third-party notices](docs/THIRD_PARTY.md) cover bundled dependencies, separately downloaded runtimes such as Strata and llama.cpp, and model packages.
