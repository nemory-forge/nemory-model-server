# Nemory Model Server

Nemory Model Server is a Windows desktop app for running local GGUF models with llama.cpp. It can serve models to Nemory, a self-hosted second brain, and other OpenAI-compatible clients.

- Start and stop the server, see loaded profiles and live GPU status, and view API activity.
- Import existing GGUF files or download models from the Hugging Face catalog.
- Configure model profiles with separate API model IDs, context sizes, and GPU and memory settings.
- Use the local HTTP or HTTPS API. Private LAN access and API keys are configurable. LAN endpoints are discoverable via DNS-SD.
- Export the public HTTPS certificate for certificate verification on a client such as Nemory.

Chat, streaming, tool calls, reasoning, and structured output depend on the selected model, its template, and the installed llama.cpp build. The client executes tools.

## Getting started

1. Install the Windows x64 app and select separate folders for server data and models in the first-run wizard.
2. In **Settings → Runtimes & updates**, download the matching NVIDIA (CUDA) or AMD Radeon (Vulkan) runtime. Use **Graphics devices for the model server** to select one device or two. In two-device mode, each model profile uses its assigned GPU and clients use the same API address.
3. Under **My models**, add a local GGUF file or download one from the catalog. Start the server and select its profile.
4. Copy the base URL ending in `/v1` from **API & access** into the client. For HTTPS, import the exported public certificate into that client. If API keys are enabled, configure a bearer key in the client.

The app and installer support English and German. The app includes the manual, also available in [English](app/ANLEITUNG.en.html) and [German](app/ANLEITUNG.html).

## GPU and memory

In two-device mode, each GPU can run its own model profile. The API routes requests by model ID. Loading checks use the shared system RAM available at that moment, including memory used by an integrated AMD GPU, and keep a 1.5 GiB reserve for Windows. VRAM headroom applies when llama.cpp chooses the GPU offload automatically. The optional `mmap` setting reads weights from their existing GGUF file. The context and compute buffers still need RAM or VRAM.

The tested hardware combination is one NVIDIA card and an AMD integrated GPU. Testing on pairs of dedicated cards is welcome. See the [hardware checks](CONTRIBUTING.md#gpu-testing--gpu-tests).

## Version 0.1.19

See the release notes in [English](docs/releases/notes-0.1.19.en.txt) and [German](docs/releases/notes-0.1.19.de.txt).

## Development

The UI uses React, TypeScript, and Vite. Tauri 2 and Rust handle the Windows desktop integration. A Node.js gateway serves the local and LAN API and forwards requests to llama.cpp. The standalone Rust helper announces LAN endpoints via mDNS.

See [Windows development and packaging](docs/BUILD.md) for prerequisites, tests, and how to build the installer.

## Contributing

Ideas, bug reports, and improvements are welcome. See [how to contribute in English or German](CONTRIBUTING.md).

## License

Nemory Model Server is available under the [MIT License](LICENSE). The [third-party notices](docs/THIRD_PARTY.md) document the terms that apply to dependencies and bundled components.
