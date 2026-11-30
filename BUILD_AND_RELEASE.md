# Build & Release

## Dev prerequisites
- Rust stable MSVC toolchain.
- Visual Studio Build Tools: Desktop development with C++, including the Windows x64 SDK resource compiler.
- WebView2 Runtime.
- Node.js LTS only for frontend build tooling.
- Tauri CLI 2.12.4 (`cargo install tauri-cli --version 2.12.4 --locked`).

## Build
- After cloning, install Git LFS and fetch the embedded runtime binaries with `git lfs pull`.
- `cargo fmt --check`
- `cargo clippy --all-targets --all-features -- -D warnings`
- `cargo test --all`
- frontend typecheck/lint/test
- `.\build-release.ps1` builds a timestamped `dist\release-<date>` directory containing the portable EXE, NSIS setup EXE, and `SHA256SUMS.txt`.
- Verify both artifacts on a clean Windows VM.
- Run `Publish-to-GitHub.bat` only when intentionally publishing the version declared in `src-tauri/tauri.conf.json`; the script may push source, LFS assets, and release artifacts to the configured repository.

## Bundled llama.cpp runtime
The bundled runtime is llama.cpp **1.1.0** at commit `171527522610996f5f0acf12334e185156ca8f44`. Rebuild it from the official source with MSVC and static CRT so no MSVC runtime DLLs are needed for CPU/Vulkan:

```powershell
git clone --depth 1 --branch v1.1.0 https://github.com/ggml-org/llama.cpp
# CPU
cmake -S llama.cpp -B build-cpu -G Ninja -DCMAKE_BUILD_TYPE=Release `
  -DBUILD_SHARED_LIBS=OFF -DGGML_NATIVE=OFF -DGGML_OPENMP=OFF `
  -DCMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded -DLLAMA_CURL=OFF `
  -DLLAMA_BUILD_TESTS=OFF -DLLAMA_BUILD_EXAMPLES=OFF -DGGML_BACKEND_DL=OFF
cmake --build build-cpu --target llama-server
# Vulkan: add -DGGML_VULKAN=ON
# CUDA: add -DGGML_CUDA=ON -DGGML_OPENMP=OFF '-DCMAKE_CUDA_ARCHITECTURES=80;86;89;120'
# (default GGML_CUDA_FA_QUANTS includes q8_0-q8_0; do not disable it)
```

The CUDA template build is very slow with several architectures. The 1.2.0 release keeps the validated CUDA 0.9.0 binary and marks it `cuda_legacy` in the manifest; building 1.1.0 CUDA is an optional follow-up. CPU/Vulkan 1.1.0 are required for the new architectures.

Replace `src-tauri/resources/llama-server*.exe`, update the SHA-256 values and version/commit in `src-tauri/resources/runtime-manifest.json`, then rebuild. The CUDA build also needs the cublas/cudart/MSVC DLLs listed in the manifest; keep their hashes in sync. Do not copy an unverified binary into the repository.

## Distribution
- CPU, Vulkan, and CUDA `llama-server` executables and required CUDA/MSVC runtime DLLs are embedded in the application binary and extracted to `%LOCALAPPDATA%\FluxAiBot\runtime` only after SHA-256 validation.
- Portable and installed builds store application state under `%LOCALAPPDATA%\FluxAiBot`; GGUF model files are not included.
- The portable executable is a single-file distribution; Windows WebView2 Runtime remains a system prerequisite.
- Sign installer and binaries with Authenticode when certificate available.
- Publish `SHA256SUMS.txt` with each GitHub Release.
- Include licenses/notices for Tauri, runtime and all bundled dependencies.
- Runtime updates ship with the application and remain pinned by `runtime-manifest.json`.
