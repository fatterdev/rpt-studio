// Shared secret redaction (PR8).
//
// One implementation for every serialized surface the extension owns: the
// diagnostics bundle, the loss ledger, host/MCP logs and MCP tool responses.
// Pure and `vscode`-free so `scripts/test-redaction.mjs` can pin every rule
// without an editor host.
//
// The rule is deliberately conservative: a value that follows a credential key
// is replaced, not just the key, so a connection string never leaks its server
// or database name either. Redaction is idempotent.

export const REDACTED = "[REDACTED]";

// Connection-string keys whose names are useful in a diagnostic; their values
// are never useful in a public report. The key is kept (`Server=[REDACTED]`).
const CONNECTION_KEY =
  "data source|server|initial catalog|database|integrated security|encrypt|trustservercertificate|connection timeout";

// Credential keys in `key=value`, `key: value`, JSON, YAML or ini shapes. The
// whole fragment is replaced (the `Password=` / `Pwd=` key itself is a secret
// signal and the WP11 gate pins that it never reaches a file or the ledger).
const SECRET_KEY =
  "password|passwd|pwd|secret|token|api[_-]?key|apikey|access[_-]?key|account[_-]?key|client[_-]?secret|shared[_-]?access[_-]?signature|sas|user[ _-]?id|uid";

const REDACTIONS: Array<[RegExp, string]> = [
  // Connection strings: every value after a known key is redacted, so the
  // server/database/catalog names never leave the machine either.
  [new RegExp(`\\b(${CONNECTION_KEY})\\s*=\\s*[^;\\r\\n]*`, "gi"), `$1=${REDACTED}`],
  // `Password=…`, `Pwd=…`, `token=…`: the whole fragment is replaced, so the
  // `Password=` / `Pwd=` spelling never survives (the WP11 contract).
  [new RegExp(`\\b(?:${SECRET_KEY})\\s*=\\s*[^;&\\s"']*`, "gi"), REDACTED],
  // JSON/YAML/ini: `"password": "…"`, `token: …`.
  [
    new RegExp(
      `(["']?(?:${SECRET_KEY})["']?\\s*[:=]\\s*)(["']?)([^"'\\r\\n,;}]+)(\\2)`,
      "gi"
    ),
    `$1$2${REDACTED}$4`,
  ],
  // `Authorization: Bearer …` and a bare `Bearer …` token.
  [/(\bAuthorization\s*[:=]\s*)[^\r\n]+/gi, `$1${REDACTED}`],
  [/\bBearer\s+[A-Za-z0-9._~+/=-]+/gi, `Bearer ${REDACTED}`],
  // scheme://user:password@host
  [/(\b[a-z][a-z0-9+.-]*:\/\/)([^/\s:@]+):([^/\s@]+)@/gi, `$1$2:${REDACTED}@`],
  // PEM private keys (RSA, EC, OPENSSH, …).
  [
    /-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z ]*PRIVATE KEY-----/g,
    `-----BEGIN PRIVATE KEY-----${REDACTED}-----END PRIVATE KEY-----`,
  ],
];

/**
 * Removes credentials from free text. Idempotent: redacting an already
 * redacted string returns the same string.
 */
export function redactSecrets(text: string): string {
  let result = String(text ?? "");
  for (const [pattern, replacement] of REDACTIONS) {
    result = result.replace(pattern, replacement);
  }
  return result;
}

/** A log line: redacted, and never longer than a sane one-line budget. */
export function redactForLog(text: string, maxLength = 2000): string {
  const redacted = redactSecrets(text).replace(/[\r\n]+/g, " ");
  return redacted.length > maxLength ? `${redacted.slice(0, maxLength)}…` : redacted;
}

/** Serializes a value for a log or a response with every string redacted. */
export function redactJson(value: unknown, space?: number): string {
  return redactSecrets(JSON.stringify(value, null, space));
}
