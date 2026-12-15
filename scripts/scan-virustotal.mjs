import crypto from 'crypto';
import fs from 'fs';
import path from 'path';
import { fileURLToPath } from 'url';

const VT_API_BASE = 'https://www.virustotal.com/api/v3';
const VT_SMALL_FILE_LIMIT = 32 * 1024 * 1024;
const DEFAULT_POLL_ATTEMPTS = 12;
const DEFAULT_POLL_INTERVAL_MS = 10_000;

export function computeFileSha256(filePath) {
  const buf = fs.readFileSync(filePath);
  return crypto.createHash('sha256').update(buf).digest('hex').toLowerCase();
}

export function buildVirusTotalFileUrl(sha256) {
  const clean = String(sha256 || '').trim().toLowerCase();
  return `https://www.virustotal.com/gui/file/${clean}`;
}

export function parseVirusTotalStats(statsObj, scannedAt = null, status = 'completed') {
  const s = statsObj && typeof statsObj === 'object' ? statsObj : {};
  const malicious = Number(s.malicious || 0);
  const suspicious = Number(s.suspicious || 0);
  const harmless = Number(s.harmless || 0);
  const undetected = Number(s.undetected || 0);
  const timeout = Number(s.timeout || 0);
  const confirmedTimeout = Number(s['confirmed-timeout'] || 0);
  const failure = Number(s.failure || 0);
  const unsupported = Number(s['type-unsupported'] || 0);
  const totalEngines =
    malicious +
    suspicious +
    harmless +
    undetected +
    timeout +
    confirmedTimeout +
    failure +
    unsupported;

  return {
    malicious,
    suspicious,
    harmless,
    undetected,
    totalEngines,
    scannedAt,
    status,
  };
}

export function formatSha256Sums(entries) {
  return (
    entries
      .filter((entry) => entry && entry.sha256 && entry.fileName)
      .map((entry) => `${entry.sha256.toLowerCase()}  ${entry.fileName}`)
      .join('\n') + '\n'
  );
}

export function extractVersionFromInstallerName(fileName) {
  const m = String(fileName || '').match(/^ENJOYTRUCKERS_([0-9]+\.[0-9]+\.[0-9]+)_x64-setup\.exe$/);
  return m ? m[1] : null;
}

export function pickLatestInstaller(files, preferredVersion = null) {
  if (preferredVersion) {
    const cleanVer = String(preferredVersion).replace(/^v/i, '');
    const exact = `ENJOYTRUCKERS_${cleanVer}_x64-setup.exe`;
    if (files.includes(exact)) return exact;
  }
  const matches = files
    .filter((f) => /^ENJOYTRUCKERS_.*_x64-setup\.exe$/.test(f))
    .sort((a, b) => a.localeCompare(b, undefined, { numeric: true }));
  return matches.length > 0 ? matches[matches.length - 1] : null;
}

export function pickLatestMsix(files, preferredVersion = null) {
  if (preferredVersion) {
    const cleanVer = String(preferredVersion).replace(/^v/i, '');
    const exact = `ENJOYTRUCKERS_${cleanVer}_x64.msix`;
    if (files.includes(exact)) return exact;
  }
  const matches = files
    .filter((f) => /^ENJOYTRUCKERS_.*_x64\.msix$/.test(f))
    .sort((a, b) => a.localeCompare(b, undefined, { numeric: true }));
  return matches.length > 0 ? matches[matches.length - 1] : null;
}

export function buildSecurityManifest({
  version,
  generatedAt = new Date().toISOString(),
  publicRepo = 'ENJOYTRUCKERS/ENJOYTRUCKERS-Digital-Tachograph',
  commitSha = null,
  workflowRunUrl = null,
  releaseUrl = null,
  builtOn = 'github-hosted',
  artifacts = {},
}) {
  const cleanVer = String(version || '').replace(/^v/i, '');
  const normalizedVersion = cleanVer ? `v${cleanVer}` : null;
  return {
    version: normalizedVersion,
    generatedAt,
    publicRepo,
    commitSha,
    workflowRunUrl,
    releaseUrl,
    builtOn,
    artifacts,
  };
}

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

async function fetchVtFileReport(sha256, apiKey) {
  const res = await fetch(`${VT_API_BASE}/files/${sha256}`, {
    headers: { 'x-apikey': apiKey, accept: 'application/json' },
  });
  if (res.status === 404) {
    return null;
  }
  if (!res.ok) {
    const errText = await res.text().catch(() => '');
    throw new Error(`VirusTotal GET /files/${sha256} failed (${res.status}): ${errText.slice(0, 200)}`);
  }
  const json = await res.json();
  const attrs = json?.data?.attributes || {};
  const stats = attrs.last_analysis_stats;
  if (!stats || typeof stats !== 'object') {
    return null;
  }
  const scannedAt =
    typeof attrs.last_analysis_date === 'number'
      ? new Date(attrs.last_analysis_date * 1000).toISOString()
      : new Date().toISOString();
  const parsed = parseVirusTotalStats(stats, scannedAt, 'completed');
  return parsed.totalEngines > 0 ? parsed : null;
}

async function uploadAndPollVtFile(filePath, sha256, apiKey) {
  const stat = fs.statSync(filePath);
  let uploadEndpoint = `${VT_API_BASE}/files`;

  if (stat.size > VT_SMALL_FILE_LIMIT) {
    const urlRes = await fetch(`${VT_API_BASE}/files/upload_url`, {
      headers: { 'x-apikey': apiKey, accept: 'application/json' },
    });
    if (!urlRes.ok) {
      throw new Error(`VirusTotal GET /files/upload_url failed (${urlRes.status})`);
    }
    const urlJson = await urlRes.json();
    if (typeof urlJson?.data === 'string' && urlJson.data) {
      uploadEndpoint = urlJson.data;
    }
  }

  const fileBytes = fs.readFileSync(filePath);
  const form = new FormData();
  form.append('file', new Blob([fileBytes]), path.basename(filePath));

  const uploadRes = await fetch(uploadEndpoint, {
    method: 'POST',
    headers: { 'x-apikey': apiKey },
    body: form,
  });
  if (!uploadRes.ok) {
    const errText = await uploadRes.text().catch(() => '');
    throw new Error(`VirusTotal upload failed (${uploadRes.status}): ${errText.slice(0, 200)}`);
  }
  const uploadJson = await uploadRes.json();
  const analysisId = uploadJson?.data?.id;
  if (!analysisId) {
    return parseVirusTotalStats({}, new Date().toISOString(), 'queued');
  }

  for (let i = 0; i < DEFAULT_POLL_ATTEMPTS; i += 1) {
    await sleep(DEFAULT_POLL_INTERVAL_MS);
    const pollRes = await fetch(`${VT_API_BASE}/analyses/${encodeURIComponent(analysisId)}`, {
      headers: { 'x-apikey': apiKey, accept: 'application/json' },
    });
    if (!pollRes.ok) continue;
    const pollJson = await pollRes.json();
    const attrs = pollJson?.data?.attributes || {};
    if (attrs.status === 'completed' && attrs.stats) {
      const scannedAt =
        typeof attrs.date === 'number'
          ? new Date(attrs.date * 1000).toISOString()
          : new Date().toISOString();
      const parsed = parseVirusTotalStats(attrs.stats, scannedAt, 'completed');
      if (parsed.totalEngines > 0) {
        return parsed;
      }
    }
  }

  // Fallback check on file object in case analysis finished between polls
  const lateReport = await fetchVtFileReport(sha256, apiKey).catch(() => null);
  if (lateReport) return lateReport;

  return parseVirusTotalStats({}, new Date().toISOString(), 'queued');
}

export async function inspectArtifact(filePath, options = {}) {
  const { apiKey = '', skipUpload = false } = options;
  const sha256 = computeFileSha256(filePath);
  const sizeBytes = fs.statSync(filePath).size;
  const fileName = path.basename(filePath);
  const virusTotalUrl = buildVirusTotalFileUrl(sha256);

  let virusTotalStats = null;
  if (apiKey) {
    try {
      virusTotalStats = await fetchVtFileReport(sha256, apiKey);
      if (!virusTotalStats && !skipUpload) {
        console.log(`[VirusTotal] Uploading ${fileName} (${sha256.slice(0, 12)}...)...`);
        virusTotalStats = await uploadAndPollVtFile(filePath, sha256, apiKey);
      } else if (!virusTotalStats && skipUpload) {
        virusTotalStats = parseVirusTotalStats({}, null, 'not_submitted');
      }
    } catch (error) {
      console.warn(`[VirusTotal] Warning for ${fileName}:`, error?.message || String(error));
      virusTotalStats = parseVirusTotalStats({}, new Date().toISOString(), 'error');
    }
  }

  return {
    fileName,
    sha256,
    sizeBytes,
    virusTotalUrl,
    virusTotalStats,
  };
}

function parseCliArgs(argv) {
  const opts = {
    dir: path.join(process.cwd(), 'public', 'downloads'),
    version: null,
    output: null,
    checksums: null,
    repo: 'ENJOYTRUCKERS/ENJOYTRUCKERS-Digital-Tachograph',
    commit: process.env.GITHUB_SHA || null,
    workflowUrl: null,
    releaseUrl: null,
    builtOn: 'github-hosted',
    skipUpload: false,
  };

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    const next = () => argv[++i];
    if (arg === '--dir') opts.dir = path.resolve(next());
    else if (arg === '--version') opts.version = next();
    else if (arg === '--output') opts.output = path.resolve(next());
    else if (arg === '--checksums') opts.checksums = path.resolve(next());
    else if (arg === '--repo') opts.repo = next();
    else if (arg === '--commit') opts.commit = next();
    else if (arg === '--workflow-url') opts.workflowUrl = next();
    else if (arg === '--release-url') opts.releaseUrl = next();
    else if (arg === '--built-on') opts.builtOn = next();
    else if (arg === '--skip-upload') opts.skipUpload = true;
  }

  if (!opts.output) opts.output = path.join(opts.dir, 'security-manifest.json');
  if (!opts.checksums) opts.checksums = path.join(opts.dir, 'SHA256SUMS.txt');
  return opts;
}

export async function runCli(argv = process.argv.slice(2)) {
  const opts = parseCliArgs(argv);
  if (!fs.existsSync(opts.dir)) {
    throw new Error(`Artifact directory does not exist: ${opts.dir}`);
  }

  const allFiles = fs.readdirSync(opts.dir).filter((name) => {
    const full = path.join(opts.dir, name);
    return fs.statSync(full).isFile();
  });

  const installerName = pickLatestInstaller(allFiles, opts.version);
  const msixName = pickLatestMsix(allFiles, opts.version);
  const pluginName = allFiles.includes('enjoy_telemetry.dll') ? 'enjoy_telemetry.dll' : null;

  let resolvedVersion = opts.version;
  if (!resolvedVersion && fs.existsSync(path.join(opts.dir, 'latest.json'))) {
    try {
      const latest = JSON.parse(fs.readFileSync(path.join(opts.dir, 'latest.json'), 'utf8'));
      if (latest?.version) resolvedVersion = latest.version;
    } catch {
      // Ignore invalid latest.json
    }
  }
  if (!resolvedVersion && installerName) {
    resolvedVersion = extractVersionFromInstallerName(installerName);
  }

  const apiKey = String(process.env.VIRUSTOTAL_API_KEY || '').trim();
  const artifacts = {};
  const checksumEntries = [];

  if (installerName) {
    const info = await inspectArtifact(path.join(opts.dir, installerName), {
      apiKey,
      skipUpload: opts.skipUpload,
    });
    artifacts.installer = info;
    checksumEntries.push(info);
  }

  if (msixName) {
    const info = await inspectArtifact(path.join(opts.dir, msixName), {
      apiKey,
      skipUpload: opts.skipUpload,
    });
    artifacts.msix = info;
    checksumEntries.push(info);
  }

  if (pluginName) {
    const info = await inspectArtifact(path.join(opts.dir, pluginName), {
      apiKey,
      skipUpload: opts.skipUpload,
    });
    artifacts.plugin = info;
    checksumEntries.push(info);
  }

  const cleanVer = resolvedVersion ? String(resolvedVersion).replace(/^v/i, '') : null;
  const releaseUrl =
    opts.releaseUrl ||
    (cleanVer ? `https://github.com/${opts.repo}/releases/tag/v${cleanVer}` : null);

  const manifest = buildSecurityManifest({
    version: resolvedVersion,
    publicRepo: opts.repo,
    commitSha: opts.commit,
    workflowRunUrl: opts.workflowUrl,
    releaseUrl,
    builtOn: opts.builtOn,
    artifacts,
  });

  fs.mkdirSync(path.dirname(opts.output), { recursive: true });
  fs.writeFileSync(opts.output, JSON.stringify(manifest, null, 2) + '\n');

  fs.mkdirSync(path.dirname(opts.checksums), { recursive: true });
  fs.writeFileSync(opts.checksums, formatSha256Sums(checksumEntries));

  console.log(`[security-manifest] Wrote ${opts.output}`);
  console.log(`[security-manifest] Wrote ${opts.checksums}`);
  for (const entry of checksumEntries) {
    const vtLabel = entry.virusTotalStats
      ? `${entry.virusTotalStats.malicious}/${entry.virusTotalStats.totalEngines} (${entry.virusTotalStats.status})`
      : 'no API key (link ready)';
    console.log(`  - ${entry.fileName}: sha256=${entry.sha256} | VT=${vtLabel}`);
  }
  return manifest;
}

const isEntrypoint =
  Boolean(process.argv[1]) &&
  path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);

if (isEntrypoint) {
  runCli().catch((err) => {
    console.error('[scan-virustotal] Failed:', err);
    process.exit(1);
  });
}
