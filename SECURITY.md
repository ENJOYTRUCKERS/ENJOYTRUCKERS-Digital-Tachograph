# Security Policy

## Supported Versions

Only the latest release tag published from `main` is actively supported with security updates.

## Binary Verification Policy

All official Windows binaries (`ENJOYTRUCKERS_*_x64-setup.exe`, `ENJOYTRUCKERS_*_x64.msix`, and `enjoy_telemetry.dll`) are built transparently from public source on GitHub-hosted `windows-latest` runners:

1. **SHA-256 Checksums**: Every release publishes `SHA256SUMS.txt` and `security-manifest.json`.
2. **Build Provenance Attestation**: Binaries are attested via GitHub `actions/attest-build-provenance` so anyone can verify with `gh attestation verify <file> --repo ENJOYTRUCKERS/ENJOYTRUCKERS-Digital-Tachograph`.
3. **VirusTotal Verification**: Hashes and automated VirusTotal scan links are published per release and mirrored to [https://portal.truckers.jp/desktop](https://portal.truckers.jp/desktop).
4. **False-Positive Mitigation**: Release binaries are submitted as a developer to Microsoft Security Intelligence (`https://www.microsoft.com/en-us/wdsi/filesubmission`) to clear Windows Defender / SmartScreen false positives.
5. **Microsoft Store (MSIX)**: Store packages disable self-updating and bundle `enjoy_telemetry.dll` inside the signed MSIX container rather than fetching executable DLLs over HTTP.

## Reporting a Vulnerability

If you discover a security vulnerability in **ENJOYTRUCKERS Desktop** or **enjoy_telemetry.dll**, please report it privately via GitHub Security Advisories (`https://github.com/ENJOYTRUCKERS/ENJOYTRUCKERS-Digital-Tachograph/security/advisories/new`) or contact the ENJOYTRUCKERS maintainers rather than opening a public issue.
