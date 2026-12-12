# Third-party components

The [MIT license](../LICENSE) covers the Nemory Model Server source. The components below retain their own licenses.

## Windows installer

- The installer includes the project's license as `LICENSE.txt`. The `runtime-payload/licenses` directory contains the notices for bundled dependencies.
- `Frontend-Licenses.txt` includes the notices for packages used in the bundled frontend, including React, Lucide, and the Tauri JavaScript packages. Their exact versions come from [package-lock.json](../app/package-lock.json).
- `Rust-App-Licenses.html` and `Rust-Discovery-Licenses.html` contain the Rust license texts and links to the exact published source archives. Those links also provide the source for dependencies under the [Mozilla Public License 2.0](https://www.mozilla.org/en-US/MPL/2.0/). The reports use the [app](../app/src-tauri/Cargo.lock) and [discovery helper](../app/mdns/Cargo.lock) lockfiles.
- The installer bundles the Windows [Node.js](https://nodejs.org/) binary for the gateway and the matching distribution's complete `Node-LICENSE.txt`.
- The installer embeds Microsoft's unmodified x64 WebView2 Evergreen Standalone Installer. [Microsoft WebView2 distribution documentation](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution#the-evergreen-standalone-installer)

## Downloads managed by the app

- The app downloads the official [llama.cpp](https://github.com/ggml-org/llama.cpp) CUDA and Vulkan builds separately from the Windows installer. See the [llama.cpp MIT notice](../app/installer/licenses/llama-cpp-LICENSE.txt) and the accompanying notices in the downloaded packages.
- The NVIDIA CUDA libraries have separate terms. See the [CUDA 12.4 terms](../app/installer/licenses/NVIDIA-CUDA-12.4-EULA.html) for that version.
- Models and companion files downloaded from Hugging Face have the licenses listed by their publishers. Check the license for each model and its files.

### Strata

- NMS downloads Strata Control and the NVIDIA CUDA engines from [upstream Strata releases](https://github.com/Niko1221/Strata/releases) when requested in the app. The Strata project and engine are licensed under MIT, copyright © 2026 Niko1221 and the Strata contributors. See the [upstream MIT license](https://github.com/Niko1221/Strata/blob/main/LICENSE).
- The upstream downloads carry license notices for their included components. Within a version under the NMS server folder's `strata/managed`, the engine packages keep their notices in their respective `engine/managed/licenses` directories. They include notices for statically linked components and, where shipped, NVIDIA or Microsoft runtime libraries. See [Strata's credits and component licenses](https://github.com/Niko1221/Strata/blob/main/docs/HOW_IT_WORKS.md#license).
- Model and draft packages retain their own license terms. For example, the upstream [Qwen4-35B-A3B Strata model card](https://huggingface.co/strata-engine/Qwen4-35B-A3B-Strata#licence) lists Apache 2.0 for the model. Check the license notices for the exact model and companion files you download.
