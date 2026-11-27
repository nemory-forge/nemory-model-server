# Third-party components

- [Tauri](https://github.com/tauri-apps/tauri) provides the desktop shell. The [MIT notice](../app/installer/licenses/Tauri-LICENSE-MIT.txt) is retained here.
- [Node.js](https://nodejs.org/) runs the gateway. Installer builds include the Node.js distribution notice for the bundled executable.
- [Microsoft Edge WebView2](https://developer.microsoft.com/microsoft-edge/webview2/) renders the UI. The Microsoft prerequisite installer is supplied separately to the packaging script.
- [llama.cpp](https://github.com/ggml-org/llama.cpp) is fetched separately by the runtime installer. See the [MIT notice](../app/installer/licenses/llama-cpp-LICENSE.txt).
- The NVIDIA CUDA runtime is fetched separately for a NVIDIA-enabled llama.cpp build. See the [CUDA 12.4 terms](../app/installer/licenses/NVIDIA-CUDA-12.4-EULA.html) for that version.
- GGUF files fetched through the Hugging Face catalog have their own licenses. Check the model card and publisher for the terms for each download.

The npm and Cargo lockfiles record the versions of the other source dependencies. Third-party software remains subject to its own terms.
