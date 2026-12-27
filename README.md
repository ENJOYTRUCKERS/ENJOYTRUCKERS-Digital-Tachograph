# ENJOYTRUCKERS Desktop (DTS-G1D3 デジタルタコグラフ & テレメトリプラグイン)

ENJOYTRUCKERS Desktop is an open-source (**MIT License**) Tauri v2 desktop companion and SCS Telemetry SDK 1.16 plugin (`enjoy_telemetry.dll`) for **Euro Truck Simulator 2** and **American Truck Simulator**.

- **日本語概要**: ENJOYTRUCKERS VTC 公式の ETS2 / ATS 用デジタルタコグラフ・技能研修録画＆走行解析クライアントです。会員・研修生の皆様が安心して導入できるよう、クライアント本体および C++ プラグインのソースコードを 100% 公開し、GitHub 公式ランナーでのクリーンビルド・来歴証明・SHA-256 チェックサム・VirusTotal スキャン結果を公開しています。

## Repository Contents

- `apps/desktop/`: Tauri v2 React/TypeScript frontend + Rust backend (`apps/desktop/src-tauri/`)
- `apps/desktop/msix/`: Microsoft Store (MSIX) Desktop Bridge packaging manifest & build script
- `sdk/scs_sdk_1_16/`: SCS Software Telemetry SDK 1.16 headers (under `sdk_license.txt`) and the C++ `enjoy_plugin` source (`enjoy_telemetry.cpp`, `enjoy_telemetry.def`)
- `scripts/scan-virustotal.mjs`: SHA-256 / `SHA256SUMS.txt` / VirusTotal report manifest generator

## Binary Trust, Distribution & Verification（安全性の証明と確認方法）

1. **Public GitHub-Hosted Clean Builds (`windows-latest`)**
   - Official release binaries (`ENJOYTRUCKERS_*_x64-setup.exe`, `ENJOYTRUCKERS_*_x64.msix`, and `enjoy_telemetry.dll`) are compiled exclusively from this public repository on clean GitHub-hosted `windows-latest` runners via `.github/workflows/release-signed.yml`.
2. **Cryptographic Build Provenance (GitHub Artifact Attestations)**
   - Every release binary receives a SLSA/Sigstore build provenance attestation (`actions/attest-build-provenance`). You can verify locally with GitHub CLI:
     ```bash
     gh attestation verify ENJOYTRUCKERS_<version>_x64-setup.exe --repo ENJOYTRUCKERS/ENJOYTRUCKERS-Digital-Tachograph
     gh attestation verify enjoy_telemetry.dll --repo ENJOYTRUCKERS/ENJOYTRUCKERS-Digital-Tachograph
     ```
3. **SHA-256 Checksums & VirusTotal Inspection**
   - Every GitHub Release and [https://portal.truckers.jp/desktop](https://portal.truckers.jp/desktop) publishes `SHA256SUMS.txt` and `security-manifest.json` containing direct VirusTotal lookup links.
   - Verify checksums on Windows PowerShell:
     ```powershell
     Get-FileHash "ENJOYTRUCKERS_<version>_x64-setup.exe" -Algorithm SHA256
     ```
4. **Microsoft Store (MSIX)**
   - Official Microsoft Store listing: [Microsoft Store (Product ID: 9PMBP4ZGQ3LS)](https://apps.microsoft.com/detail/9PMBP4ZGQ3LS) (`ms-windows-store://pdp/?productid=9PMBP4ZGQ3LS`)
   - Store builds are packaged with `--features store` (Tauri self-updater disabled; `enjoy_telemetry.dll` bundled inside the package without runtime executable downloads) as `.msix` for Microsoft Store certification and Microsoft-managed signing.

## Building from Source (Windows)

### 1. Telemetry Plugin (`enjoy_telemetry.dll`)
Using Visual Studio Developer Command Prompt (x64):
```cmd
cd sdk\scs_sdk_1_16\enjoy_plugin
cl.exe /LD /MT /std:c++17 /I..\include enjoy_telemetry.cpp enjoy_telemetry.def user32.lib advapi32.lib shell32.lib wininet.lib /Fe:enjoy_telemetry.dll
```
Copy `enjoy_telemetry.dll` to `apps\desktop\src-tauri\resources\enjoy_telemetry.dll` if you want it bundled inside the installer.

### 2. Desktop Installer (`.exe`)
Requires Node.js 22+ and Rust stable (`x86_64-pc-windows-msvc`):
```bash
cd apps/desktop
npm ci
npx tauri build --bundles nsis
```

### 3. Microsoft Store MSIX (`.msix`)
```powershell
cd apps/desktop
npm ci
npx tauri build --no-bundle --features store
powershell -NoProfile -ExecutionPolicy Bypass -File msix\build-msix.ps1 -SelfSignTest
```

## Privacy Policy & Data Scope

- Local telemetry received from ETS2/ATS on `127.0.0.1:3001` stays on your machine unless you authenticate with your ENJOYTRUCKERS account (`portal.truckers.jp`).
- Screen capture and isolated ETS2-process audio recording run **only** during an active practical academy exam initiated by the user; microphone audio and other applications are never recorded.
- Authentication tokens stored locally are protected via OS keyring / AES-256-GCM bound to the local machine identifier.
- No advertisements or third-party tracking SDKs exist in this repository.

## License

- Desktop application & `enjoy_plugin`: [MIT License](LICENSE)
- SCS Telemetry SDK 1.16 headers (`sdk/scs_sdk_1_16/include/`): SCS Software license (`sdk/scs_sdk_1_16/sdk_license.txt`)
