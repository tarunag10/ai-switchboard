import { Copy, Scissors } from "@phosphor-icons/react";
import { useEffect, useState } from "react";
import {
  canCopyCompressionResult,
  compressionModeDescriptions,
  compressionModeLabels,
  compressionModes,
  compressText,
  describeCompressionEngine,
  formatCount,
  formatSavingsPercent,
  loadCompressionEngineInfo,
  parseKeepPhrases,
  parseTokenBudget,
  verificationRows,
  verificationStatusLabel,
  type CompressionEngineInfo,
  type CompressionMode,
  type CompressionResult,
} from "../lib/compressionStudio";

function savingsSummary(result: CompressionResult): string {
  if (result.estimatedTokenSavingsPercent === null) return "Savings unavailable";
  return `${formatSavingsPercent(result.estimatedTokenSavingsPercent)} estimated token savings`;
}

export function CompressionStudioPanel() {
  const [text, setText] = useState("");
  const [mode, setMode] = useState<CompressionMode>("lossless");
  const [tokenBudget, setTokenBudget] = useState("");
  const [keepPhrases, setKeepPhrases] = useState("");
  const [engineInfo, setEngineInfo] = useState<CompressionEngineInfo | null>(null);
  const [result, setResult] = useState<CompressionResult | null>(null);
  const [compressing, setCompressing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [copyStatus, setCopyStatus] = useState<string | null>(null);

  useEffect(() => {
    void loadCompressionEngineInfo()
      .then(setEngineInfo)
      .catch(() => undefined);
  }, []);

  async function runCompression() {
    setError(null);
    setCopyStatus(null);
    setResult(null);
    if (text.trim().length === 0) {
      setError("Enter some text to compress.");
      return;
    }
    setCompressing(true);
    try {
      const next = await compressText(text, {
        mode,
        tokenBudget: parseTokenBudget(tokenBudget),
        keepPhrases: parseKeepPhrases(keepPhrases),
      });
      setResult(next);
    } catch (reason) {
      setResult(null);
      setError(reason instanceof Error ? reason.message : "Compression failed.");
    } finally {
      setCompressing(false);
    }
  }

  async function copyOutput(output: string) {
    setCopyStatus(null);
    if (!result || !canCopyCompressionResult(result) || compressing) return;
    try {
      if (!navigator.clipboard?.writeText) {
        throw new Error("Clipboard is unavailable in this environment.");
      }
      await navigator.clipboard.writeText(output);
      setCopyStatus("Copied compressed text to clipboard.");
    } catch (reason) {
      setCopyStatus(reason instanceof Error ? reason.message : "Copy failed.");
    }
  }

  const compressedOutput = result ? result.compressedText : "";

  return (
    <section
      className="optimize-minimal compression-studio"
      aria-labelledby="compression-studio-title"
    >
      <div className="optimize-card__head">
        <div className="optimize-card__title-row">
          <span className="optimize-card__title-icon" aria-hidden="true">
            <Scissors weight="duotone" />
          </span>
          <div>
            <h2 id="compression-studio-title">Compression studio</h2>
            <p className="optimize-minimal__meta">
              Compress prompt text locally and inspect token savings, verification checks, and
              applied passes before use.
            </p>
          </div>
        </div>
      </div>

      {engineInfo ? (
        <p className="optimize-minimal__meta">{describeCompressionEngine(engineInfo)}</p>
      ) : null}

      <label className="optimize-project-row">
        <span className="optimize-project-row__main">
          <span className="optimize-project-row__name">Text to compress</span>
        </span>
        <textarea
          className="settings-transfer__textarea"
          aria-label="Text to compress"
          placeholder="Paste prompt text, logs, or documents…"
          rows={6}
          value={text}
          disabled={compressing}
          onChange={(event) => { setText(event.target.value); setResult(null); setCopyStatus(null); }}
        />
      </label>

      <label className="optimize-project-row">
        <span className="optimize-project-row__main">
          <span className="optimize-project-row__name">Mode</span>
          <span className="optimize-minimal__meta">{compressionModeDescriptions[mode]}</span>
        </span>
        <select
          aria-label="Compression mode"
          value={mode}
          disabled={compressing}
          onChange={(event) => { setMode(event.target.value as CompressionMode); setResult(null); setCopyStatus(null); }}
        >
          {compressionModes.map((option) => (
            <option key={option} value={option}>
              {compressionModeLabels[option]}
            </option>
          ))}
        </select>
      </label>

      <label className="optimize-project-row">
        <span className="optimize-project-row__main">
          <span className="optimize-project-row__name">Token budget</span>
          <span className="optimize-minimal__meta">
            Optional advisory target. The engine will not remove unverified content to reach it.
          </span>
        </span>
        <input
          aria-label="Token budget"
          inputMode="numeric"
          placeholder="Optional"
          value={tokenBudget}
          disabled={compressing}
          onChange={(event) => { setTokenBudget(event.target.value); setResult(null); setCopyStatus(null); }}
        />
      </label>

      <label className="optimize-project-row">
        <span className="optimize-project-row__main">
          <span className="optimize-project-row__name">Keep phrases</span>
          <span className="optimize-minimal__meta">
            Comma-separated phrases that must survive compression.
          </span>
        </span>
        <input
          aria-label="Keep phrases"
          placeholder="e.g. rollback, incident-42"
          value={keepPhrases}
          disabled={compressing}
          onChange={(event) => { setKeepPhrases(event.target.value); setResult(null); setCopyStatus(null); }}
        />
      </label>

      <div className="settings-transfer__actions">
        <button
          className="primary-button"
          type="button"
          onClick={() => void runCompression()}
          disabled={compressing}
        >
          <Scissors weight="bold" size={14} aria-hidden="true" />
          {compressing ? "Compressing…" : "Compress"}
        </button>
        <button
          className="secondary-button secondary-button--small"
          type="button"
          onClick={() => void copyOutput(compressedOutput)}
          disabled={!result || compressing || !canCopyCompressionResult(result)}
        >
          <Copy weight="bold" size={12} aria-hidden="true" />
          Copy output
        </button>
      </div>

      {error ? (
        <p className="install-progress__error" role="alert">
          {error}
        </p>
      ) : null}

      {!result && !error ? (
        <p className="loading-copy">
          {compressing
            ? "Compressing text…"
            : "Paste text above and compress it to inspect token savings and verification checks."}
        </p>
      ) : null}

      {result ? (
        <>
          {!canCopyCompressionResult(result) ? (
            <p role="status" className="optimize-minimal__meta">
              {result.verification.checks.includes("budget:exceeded")
                ? "Estimated budget exceeded. Required content was not removed; copying is disabled."
                : "Verified preservation is unavailable. Copying is disabled."}
            </p>
          ) : null}
          <div className="compression-overview__totals" aria-live="polite">
            <strong>
              {`${formatCount(result.estimatedTokensBefore)} → ${formatCount(result.estimatedTokensAfter)} estimated tokens`}
            </strong>
            <span>{`${savingsSummary(result)} · ${result.confidence} confidence`}</span>
          </div>

          <ul className="compression-overview__rows" aria-label="Compression statistics">
            <li className="compression-overview__row">
              <span className="compression-overview__row-label">Characters</span>
              <span className="compression-overview__row-value">
                {`${formatCount(result.originalChars)} → ${formatCount(result.compressedChars)}`}
              </span>
            </li>
            <li className="compression-overview__row">
              <span className="compression-overview__row-label">Bytes</span>
              <span className="compression-overview__row-value">
                {`${formatCount(result.originalBytes)} → ${formatCount(result.compressedBytes)}`}
              </span>
            </li>
            <li className="compression-overview__row">
              <span className="compression-overview__row-label">Omitted sentences</span>
              <span className="compression-overview__row-value">
                {formatCount(result.omittedSentences)}
              </span>
            </li>
          </ul>

          <div className="compression-studio__block">
            <h3>Verification</h3>
            <ul className="compression-overview__rows" aria-label="Verification checklist">
              {verificationRows(result.verification).map((row) => (
                <li className="compression-overview__row" key={row.id}>
                  <span className="compression-overview__row-label">{row.label}</span>
                  <span className="compression-overview__row-value">
                    {verificationStatusLabel(row.status)}
                  </span>
                </li>
              ))}
            </ul>
            {result.verification.checks.length > 0 ? (
              <ul className="compression-overview__caveats" aria-label="Verification notes">
                {result.verification.checks.map((check, index) => (
                  <li key={`${check}-${index}`}>{check}</li>
                ))}
              </ul>
            ) : null}
          </div>

          {result.passesApplied.length > 0 ? (
            <div className="compression-studio__block">
              <h3>Applied passes</h3>
              <ul className="compression-overview__caveats" aria-label="Applied passes">
                {result.passesApplied.map((appliedPass, index) => (
                  <li key={`${appliedPass}-${index}`}>{appliedPass}</li>
                ))}
              </ul>
            </div>
          ) : null}

          {result.legend ? (
            <div className="compression-studio__block">
              <h3>Legend</h3>
              <p className="optimize-minimal__meta">{result.legend}</p>
            </div>
          ) : null}

          <div className="compression-studio__block">
            <h3>Compressed output</h3>
            <pre className="optimize-minimal__mono">{result.compressedText}</pre>
          </div>
        </>
      ) : null}

      {copyStatus ? (
        <p className="optimize-minimal__meta" role="note">
          {copyStatus}
        </p>
      ) : null}
    </section>
  );
}
