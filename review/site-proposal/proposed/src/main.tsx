import { useState } from "react";
import { createRoot } from "react-dom/client";
import { Analytics } from "@vercel/analytics/react";
import { SpeedInsights } from "@vercel/speed-insights/react";
import {
  Activity,
  Cable,
  CheckCircle2,
  Download,
  Github,
  GitPullRequest,
  Menu,
  PlugZap,
  Route,
  ShieldCheck,
  SlidersHorizontal,
  TerminalSquare,
  X,
  Zap,
} from "lucide-react";
import "./styles.css";

declare global {
  interface Window {
    dataLayer?: unknown[];
  }
}

const githubUrl = "https://github.com/tarunag10/ai-switchboard";
const publicReleaseUrl = "https://github.com/tarunag10/ai-switchboard/releases/tag/v0.0.0";
const localDmgUrl = "https://github.com/tarunag10/ai-switchboard/releases/download/v0.0.0/Mac-AI-Switchboard_0.0.0-signed-notarized-aarch64.dmg";
const localDmgChecksumUrl = `${localDmgUrl}.sha256`;

const track = (event: string, label?: string, value?: string) => {
  window.dataLayer?.push({
    event,
    label,
    value,
    timestamp: new Date().toISOString(),
  });
};

const featureRows = [
  ["Claude Code + Codex", "Supported source scope", "Local Headroom routing where supported; installed evidence is pending"],
  ["RTK", "Shell output", "Compress command output in supported workflows"],
  ["Repo Intelligence", "Read-only packs", "Local repo summaries and copyable agent handoffs"],
  ["Other clients", "Guided / gated", "Support varies; some native setup remains manual"],
];

const patchLines = [
  ["Claude Code", "Supported route", "green"],
  ["Codex", "Supported route", "teal"],
  ["RTK", "Shell output", "amber"],
  ["Repo packs", "Read-only context", "orange"],
];

const statusCards = [
  ["v0.0.0", "Latest GitHub release"],
  ["0.0.2", "Website candidate"],
  ["Apple Silicon", "DMG target"],
  ["Pending", "Candidate Mac checks"],
];

const requirementRows = [
  ["Published release", "Available", "v0.0.0 is the latest GitHub release, dated 5 July 2026"],
  ["Website build", "Verification pending", "A v0.0.2 DMG and checksum are staged; source and macOS checks are outstanding"],
  ["Platform", "Apple Silicon", "The documented DMG targets Apple Silicon Macs"],
  ["Install proof", "Not confirmed", "No current clean-install and first-run confirmation is recorded"],
];

const faqRows = [
  ["Does AI Switchboard send my prompts anywhere?", "No. The app runs on your Mac and does not add a hosted proxy to your coding workflow. Provider calls remain with the tools and providers you already use."],
  ["Where are provider keys stored?", "AI Switchboard reads local tool configuration. Keys are not embedded in this website, uploaded by the installer, or stored in browser storage."],
  ["What happens if an optimization pauses?", "The app fails open per client: your underlying tool keeps working, while the UI makes the paused savings state visible so you can investigate or roll back."],
  ["What do I need to install it?", "The documented v0.0.0 DMG targets Apple Silicon. Installed behavior has not been confirmed on a clean Mac in the current release record."],
];

function DownloadButton({ compact = false }: { compact?: boolean }) {
  return (
    <a
      className={`primary-button ${compact ? "primary-button--compact" : ""}`}
      href={localDmgUrl}
      onClick={() => track("cta_click", "download_published_release_dmg", localDmgUrl)}
      aria-label="Download AI Switchboard for Mac v0.0.0 DMG"
    >
      <Download size={compact ? 17 : 21} aria-hidden="true" />
      <span>
        <strong>Download DMG</strong>
        <small>v0.0.0 · Apple Silicon</small>
      </span>
    </a>
  );
}

function SwitchboardHero() {
  return (
    <div className="switchboard-panel" aria-label="AI Switchboard control panel preview">
      <div className="panel-top">
        <div className="panel-label">
          <img src="/assets/app-icon.png" alt="" />
          <span>AI Switchboard</span>
        </div>
        <div className="lamp-row" aria-hidden="true">
          <span className="lamp lamp--green" />
          <span className="lamp lamp--amber" />
          <span className="lamp lamp--teal" />
        </div>
      </div>

      <div className="switch-grid">
        {patchLines.map(([label, detail, tone]) => (
          <div className="patch-module" key={label}>
            <div className={`jack jack--${tone}`} />
            <div>
              <strong>{label}</strong>
              <span>{detail}</span>
            </div>
            <button type="button" aria-label={`${label} enabled`}>
              <span />
            </button>
          </div>
        ))}
      </div>

      <div className="cable-board" aria-hidden="true">
        <svg viewBox="0 0 520 190" role="img">
          <path className="wire wire--orange" d="M34 42 C120 12 174 124 248 80 S370 22 488 58" />
          <path className="wire wire--teal" d="M48 142 C132 92 202 170 282 126 S398 88 474 142" />
          <path className="wire wire--amber" d="M66 90 C158 42 204 42 270 94 S390 172 500 92" />
          <circle cx="34" cy="42" r="8" />
          <circle cx="488" cy="58" r="8" />
          <circle cx="48" cy="142" r="8" />
          <circle cx="474" cy="142" r="8" />
          <circle cx="66" cy="90" r="8" />
          <circle cx="500" cy="92" r="8" />
        </svg>
      </div>

      <div className="terminal-strip">
        <TerminalSquare size={17} />
        <span>RTK compresses supported shell output</span>
      </div>
    </div>
  );
}

function ProductStage() {
  return (
    <div className="product-stage" aria-label="AI Switchboard app preview">
      <div className="window-chrome">
        <div className="window-lamps" aria-hidden="true">
          <span />
          <span />
          <span />
        </div>
        <span className="window-title">AI Switchboard · Home</span>
        <span className="window-status">LOCAL</span>
      </div>
      <div className="product-image-wrap">
        <img
          src="/assets/app-screenshot.png"
          alt="Illustrative AI Switchboard dashboard preview"
        />
      </div>
      <div className="product-caption">
        <span><span className="pulse-dot" /> Interface preview</span>
        <strong>AI Switchboard for Mac</strong>
      </div>
    </div>
  );
}

function App() {
  const [isMenuOpen, setIsMenuOpen] = useState(false);
  const closeMenu = () => setIsMenuOpen(false);

  return (
    <>
      <header className="site-header">
        <a className="brand" href="#top" onClick={closeMenu}>
          <img src="/assets/app-icon.png" alt="" />
          <span>AI Switchboard</span>
        </a>
        <button
          className="menu-toggle"
          type="button"
          aria-label="Toggle navigation"
          aria-expanded={isMenuOpen}
          onClick={() => setIsMenuOpen((open) => !open)}
        >
          {isMenuOpen ? <X size={22} aria-hidden="true" /> : <Menu size={22} aria-hidden="true" />}
        </button>
        <nav className={isMenuOpen ? "open" : ""} aria-label="Primary">
          <a href="#routing" onClick={closeMenu}>Routing</a>
          <a href="#proof" onClick={closeMenu}>Proof</a>
          <a href="#privacy" onClick={closeMenu}>Privacy</a>
          <a href="#requirements" onClick={closeMenu}>Requirements</a>
          <a href="#faq" onClick={closeMenu}>FAQ</a>
          <a href={githubUrl} onClick={() => track("nav_click", "github", githubUrl)}>
            GitHub
          </a>
          <DownloadButton compact />
        </nav>
      </header>

      {isMenuOpen ? <button className="menu-scrim" type="button" aria-label="Close menu" onClick={closeMenu} /> : null}

      <main id="top">
        <section className="hero-section">
          <div className="hero-copy">
            <p className="eyeline">Local-first control for AI coding workflows</p>
            <h1>Route. Compress. Recover.</h1>
            <p>
              A menu bar app for managing supported coding-agent routes, shell-output compression, and read-only repository context packs. Provider model calls still use the services configured in your tools.
            </p>
            <div className="hero-actions">
              <DownloadButton />
              <a
                className="ghost-button"
                href={githubUrl}
                onClick={() => track("cta_click", "github_hero", githubUrl)}
              >
                <Github size={21} aria-hidden="true" />
                View source
              </a>
            </div>
            <div className="trust-row" aria-label="Highlights">
              <span><CheckCircle2 size={16} /> Local-first</span>
              <span><Route size={16} /> Supported routes</span>
              <span><ShieldCheck size={16} /> Read-only repo packs</span>
            </div>
            <p className="download-note">
              The latest published release is v0.0.0. The website-hosted v0.0.2 build is a candidate until its source and Mac installation checks have been verified. <a href={publicReleaseUrl}>View release</a> · <a href={localDmgChecksumUrl}>Verify SHA-256</a>.
            </p>
          </div>
          <ProductStage />
        </section>

        <section className="status-rack" id="proof" aria-label="Release status">
          {statusCards.map(([value, label]) => (
            <div className="status-tile" key={label}>
              <strong>{value}</strong>
              <span>{label}</span>
            </div>
          ))}
        </section>

        <section className="section-band" id="requirements" aria-labelledby="requirements-heading">
          <div className="section-heading">
            <ShieldCheck size={24} aria-hidden="true" />
            <h2 id="requirements-heading">A straightforward install, with proof attached.</h2>
            <p>Release status and outstanding installation checks are shown before you download.</p>
          </div>
          <div className="route-table" aria-label="Install requirements and guarantees">
            {requirementRows.map(([label, state, detail]) => (
              <div className="route-row" key={label}>
                <strong>{label}</strong>
                <span>{state}</span>
                <p>{detail}</p>
              </div>
            ))}
          </div>
        </section>

        <section className="how-section" aria-labelledby="how-heading">
          <div className="section-heading section-heading--compact">
            <p className="eyeline">A calmer way to optimize</p>
            <h2 id="how-heading">From install to insight in three moves.</h2>
            <p>AI Switchboard keeps the hard parts local and the state visible, so you always know what is running and why.</p>
          </div>
          <div className="step-grid">
            <article className="step-card">
              <span className="step-number">01</span>
              <h3>Connect your tools</h3>
              <p>Detect Claude Code, Codex, RTK, and supported connectors from one menu bar setup.</p>
            </article>
            <article className="step-card">
              <span className="step-number">02</span>
              <h3>Choose your mode</h3>
              <p>Use Full optimization, RTK only, or Off. Every mode is scoped and reversible.</p>
            </article>
            <article className="step-card">
              <span className="step-number">03</span>
              <h3>See the difference</h3>
              <p>Track saved tokens, routing health, and the exact clients that need attention.</p>
            </article>
          </div>
        </section>

        <section className="section-band" id="routing">
          <div className="section-heading">
            <SlidersHorizontal size={24} />
            <h2>Managed means Switchboard owns the wiring.</h2>
            <p>It writes only its managed blocks, verifies them, watches health, and rolls them back cleanly when you turn a route off.</p>
          </div>
          <div className="route-table">
            {featureRows.map(([tool, state, detail]) => (
              <div className="route-row" key={tool}>
                <strong>{tool}</strong>
                <span>{state}</span>
                <p>{detail}</p>
              </div>
            ))}
          </div>
        </section>

        <section className="proof-grid">
          <article>
            <Cable size={26} />
            <h2>Optimization is measured, not decorative.</h2>
            <p>The app distinguishes measured, estimated, and inferred savings. Results depend on the client, provider, and workflow; no universal savings percentage is promised here.</p>
          </article>
          <article>
            <PlugZap size={26} />
            <h2>Core controls, with support stated plainly.</h2>
            <p>Use the documented modes for supported clients. Other integrations may offer a guide or read-only handoff while native setup remains gated.</p>
          </article>
          <article>
            <Activity size={26} />
            <h2>Local state, clear boundaries.</h2>
            <p>Switchboard is local-first, not offline-only. Provider requests still go to the services configured in your coding tools.</p>
          </article>
        </section>

        <section className="privacy-panel" id="privacy">
          <div>
            <Zap size={24} />
            <h2>Local-first, user-controlled.</h2>
          </div>
          <p>
            AI Switchboard runs on your Mac, keeps provider keys in local config, and treats repo memory as read-only context unless you explicitly ask it to change something.
          </p>
          <a href={githubUrl} onClick={() => track("cta_click", "github_privacy", githubUrl)}>
            <GitPullRequest size={18} aria-hidden="true" />
            Audit the repo
          </a>
        </section>

        <section className="section-band" id="faq" aria-labelledby="faq-heading">
          <div className="section-heading">
            <ShieldCheck size={24} aria-hidden="true" />
            <h2 id="faq-heading">Questions before you patch the panel?</h2>
            <p>Short answers to the questions that matter when a local utility touches your AI coding setup.</p>
          </div>
          <div className="route-table" aria-label="Frequently asked questions">
            {faqRows.map(([question, answer]) => (
              <details className="route-row" key={question}>
                <summary><strong>{question}</strong></summary>
                <p>{answer}</p>
              </details>
            ))}
          </div>
        </section>
      </main>

      <footer>
        <span>AI Switchboard</span>
        <span>Local-first AI routing for macOS today, broader clients next.</span>
      </footer>

      <Analytics />
      <SpeedInsights />
    </>
  );
}

createRoot(document.getElementById("root")!).render(<App />);
