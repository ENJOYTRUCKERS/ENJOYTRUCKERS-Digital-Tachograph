# ENJOYTRUCKERS Desktop (DTS-G1D3 デジタルタコグラフ & テレメトリプラグイン)

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Microsoft Store](https://img.shields.io/badge/Microsoft%20Store-Available-0078D4?logo=microsoft)](https://apps.microsoft.com/detail/9PMBP4ZGQ3LS)
[![Official Page](https://img.shields.io/badge/Download%20%26%20Guide-portal.truckers.jp%2Fdesktop-E11D48)](https://portal.truckers.jp/desktop)

**ENJOYTRUCKERS Desktop** is an open-source (**MIT License**) Tauri v2 desktop companion and SCS Telemetry SDK 1.16 plugin (`enjoy_telemetry.dll`) for **Euro Truck Simulator 2** and **American Truck Simulator**.

> **会員・研修生の皆様へ（導入ガイド・体験デモ）**  
> わかりやすい導入手順（3 ステップ）、画面デモ、セキュリティ解説は公式配布ページをご覧ください。  
> 👉 **[ENJOYTRUCKERS Desktop 公式配布ページ (portal.truckers.jp/desktop)](https://portal.truckers.jp/desktop)**

- **日本語概要**: ENJOYTRUCKERS VTC 公式の ETS2 / ATS 用デジタルタコグラフ・技能研修録画＆3D 走行解析クライアントです。会員・研修生の皆様が安心して導入できるよう、クライアント本体および C++ プラグインのソースコードを 100% 公開し、GitHub 公式ランナーでのクリーンビルド・来歴証明・SHA-256 チェックサム・VirusTotal スキャン結果を公開しています。

## Key Features（主な機能）

- **20Hz デジタルタコグラフ & 430 管理**: 走行速度・3 軸 G センサー（急ブレーキ・急ハンドル）・法定連続運転 430 タイマーを高精度に計測・記録
- **技能研修録画 & 3D 走行解析**: 実技試験時のみボタン 1 つで自動録画し、走行軌跡・ハンドル切れ角・ペダル操作を 3D コースマップ上で振り返り
- **DX11 純正ナビ自動埋め込み & 3D 追加スクリーン**: 追加ソフト不要でゲーム内純正ナビ枠へ表示（`F8`: 3D 追加スクリーン / `F9`: 配置調整 / `Ctrl+1`: タッチ操作）
- **マップ・DLC 自動判定 & ポータル連携**: SAKURAJIMAP や ProMods 等の導入マップを自動認識し、リアルタイムマップ・運行日報へ連携
- **ワンクリック導入 & スマホサブモニター**: Steam フォルダ自動検出によるプラグイン自動配置・異常修復、同一 Wi-Fi 内のスマホ／タブレットからのサブタコグラフ表示に対応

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
   - Every [GitHub Release](https://github.com/ENJOYTRUCKERS/ENJOYTRUCKERS-Digital-Tachograph/releases) and the [ENJOYTRUCKERS Desktop Portal](https://portal.truckers.jp/desktop) publishes `SHA256SUMS.txt` and `security-manifest.json` containing direct VirusTotal lookup links.
   - Verify checksums on Windows PowerShell:
     ```powershell
     Get-FileHash "ENJOYTRUCKERS_<version>_x64-setup.exe" -Algorithm SHA256
     ```
4. **Microsoft Store (MSIX)**
   - Official Microsoft Store listing: [Microsoft Store (Product ID: 9PMBP4ZGQ3LS)](https://apps.microsoft.com/detail/9PMBP4ZGQ3LS) (`ms-windows-store://pdp/?productid=9PMBP4ZGQ3LS`)
   - Store builds are packaged with `--features store` (Tauri self-updater disabled; `enjoy_telemetry.dll` bundled inside the package without runtime executable downloads) as `.msix` for Microsoft Store certification and Microsoft-managed signing.

## Privacy Policy & Data Scope

- Telemetry received from ETS2/ATS via `127.0.0.1:3001` stays on your machine unless you authenticate with your ENJOYTRUCKERS account (`portal.truckers.jp`).
- When using the optional companion sub-monitor feature, the local web view is served only within your local Wi-Fi/LAN network.
- DirectX 11 rendering (`enjoy_telemetry.dll`) is strictly limited to in-game tachograph/3D screen display and does not alter gameplay mechanics or read unrelated application memory.
- Screen capture and isolated ETS2-process audio recording run **only** during an active practical academy exam initiated by the user (automatically deleted 7 days after exam review completion); microphone audio and other application windows are never recorded.
- Authentication tokens stored locally are protected via OS keyring / AES-256-GCM bound to the local machine identifier.
- No advertisements or third-party tracking SDKs exist in this repository.

## Building from Source (Windows)

### Prerequisites
- Visual Studio 2022 (or Build Tools) with **Desktop development with C++** workload & Windows 10/11 SDK
- Node.js 22+
- Rust stable (`x86_64-pc-windows-msvc`)

### 1. Telemetry Plugin (`enjoy_telemetry.dll`)
Using Visual Studio Developer Command Prompt (x64):
```cmd
cd sdk\scs_sdk_1_16\enjoy_plugin
cl.exe /LD /MT /std:c++17 /I..\include enjoy_telemetry.cpp enjoy_telemetry.def user32.lib advapi32.lib shell32.lib wininet.lib /Fe:enjoy_telemetry.dll

```

Copy `enjoy_telemetry.dll` to `apps\desktop\src-tauri\resources\enjoy_telemetry.dll` if you want it bundled inside the installer.

### 2. Desktop Installer (`.exe`)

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

## License & Support

* **Desktop application & `enjoy_plugin`**: [MIT License](https://www.google.com/search?q=LICENSE)
* **SCS Telemetry SDK 1.16 headers** (`sdk/scs_sdk_1_16/include/`): SCS Software license (`sdk/scs_sdk_1_16/sdk_license.txt`)
* **Bug Reports & Feature Requests**: [GitHub Issues](https://www.google.com/search?q=https://github.com/ENJOYTRUCKERS/ENJOYTRUCKERS-Digital-Tachograph/issues) / ENJOYTRUCKERS Official Discord
* *Euro Truck Simulator 2* and *American Truck Simulator* are registered trademarks of SCS Software s.r.o. This project is an unofficial community tool and is not affiliated with or endorsed by SCS Software.
