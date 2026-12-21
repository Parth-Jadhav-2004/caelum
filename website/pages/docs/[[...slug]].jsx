import { stableVersion, nativeDesktop } from "../../Download";
import PageHead from "../../PageHead";
import { readFile } from "node:fs/promises";
import path from "node:path";
import { guideInfo } from "../../Download";
import MarkdownIt from "markdown-it";
import { ArrowLeft, ArrowRight, ArrowUpRight } from "lucide-react";
import { siteOrigin, sections, docUrl, repo, newTab } from "../../navigation";

const descriptions = {
  "": "Set up Caelum, choose a speech engine and dictate into your first text field.",
  windows: "Download the Caelum installer, set up voice dictation and try your first shortcut on Windows.",
  linux: "Choose a Caelum package for your Linux distribution and set up voice dictation.",
  troubleshooting: "Resolve common problems with Caelum shortcuts, microphones and transcription.",
  about: "Learn how Caelum brings voice dictation to Windows and Linux.",
  changelog: "See what changed in the latest stable release of Caelum.",
  privacy: "Learn where Caelum processes audio and stores your settings and transcripts.",
  security: "Find out how to report a security vulnerability in Caelum.",
  license: "Read the license terms for using and distributing Caelum.",
  notices: "Review third-party software and license notices for Caelum.",
};

const pages = sections.flatMap(([, links]) => links);

export function getStaticPaths() {
  return {
    paths: pages.map(([, slug]) => ({ params: { slug: slug ? [slug] : [] } })),
    fallback: false,
  };
}

export async function getStaticProps({ params }) {
  const slug = (params.slug || []).join("/");
  const entry = pages.find(([, id]) => id === slug);
  if (!entry) return { notFound: true };
  const [label, , guide] = entry;
  let file = guide;
  if (nativeDesktop && slug === "") file = "website/guides/start-native.md";
  if (!nativeDesktop && slug === "privacy") file = "website/guides/privacy-0.5.8.md";
  // These files are read only while generating static pages.
  let source = await readFile(
    /* turbopackIgnore: true */ path.resolve("..", file),
    "utf8",
  );
  if (slug === "windows" && !guideInfo.installer) {
    source = "# Install on Windows\n\nNo Windows installer is available for this release.";
  }
  if (file.startsWith("website/guides/")) {
    source = source.replace(/{{(appImage|installer|microphoneTab)}}/g, (_, key) => guideInfo[key]);
  }
  if (slug === "notices") {
    source = source.replace("SHA-256, licence", "licence")
      .replace(/; SHA-256:\s*`[a-f0-9]{64}`/g, "");
  }
  if (slug === "changelog") {
    const start = source.split("\n").findIndex(line => line.trim() === "## " + stableVersion);
    source = start < 0
      ? "# Changelog\n\nRelease notes are unavailable for this version."
      : "# Changelog\n\n" + source.split("\n").slice(start).join("\n")
          .split(/(?:\r?\n){2,}/).filter(block => !/SHA-?256|checksum|signing key|verification key/i.test(block)).join("\n\n")
          .replace(/\*\*Windows installation\*\*[\s\S]*?(?=\*\*What changed\*\*)/, "")
          + "\n\n[Full release notes](" + repo + "/releases)";
  }
  const md = new MarkdownIt({ html: false });
  md.renderer.rules.link_open = (tokens, idx, options, env, renderer) => {
    const token = tokens[idx];
    let href = token.attrGet("href");
    if (!/^(?:[a-z]+:|#|\/)/i.test(href)) {
      const [relative, fragment] = href.split("#");
      const destination = path.posix.join(path.posix.dirname(guide), relative);
      const page = pages.find(([, , name]) => name === destination);
      const asset = path.posix.basename(destination);
      if (page) href = docUrl(page[1]);
      else if (
        ["Newsreader-LICENSE.txt", "OFL.txt", "octicons-LICENSE.txt"].includes(
          asset,
        )
      )
        href = "/" + asset;
      else href = repo + "/blob/main/" + destination;
      token.attrSet("href", href + (fragment ? "#" + fragment : ""));
    }
    if (/^https?:/.test(href)) {
      token.attrSet("target", newTab.target);
      token.attrSet("rel", newTab.rel);
    }
    return renderer.renderToken(tokens, idx, options);
  };
  const html =
    file === "LICENSE"
      ? "<h1>License</h1><pre>" + md.utils.escapeHtml(source) + "</pre>"
      : md.render(source);
  return { props: { slug, label, html } };
}

export default function Documentation({ slug, label, html }) {
  const i = pages.findIndex(([, id]) => id === slug);
  const previous = pages[i - 1],
    next = pages[i + 1];
  return (
    <div className="docs">
      <PageHead
        title={label + " | Caelum Docs"}
        description={descriptions[slug]}
        canonical={siteOrigin + docUrl(slug)}
      />
      <header className="docsHeader">
        <a className="brand" href="/">
          <img src="/mark.svg" alt="" />
          Caelum
        </a>
        <a className="docsHome" href={docUrl("")}>
          Docs
        </a>
        <a {...newTab} href={repo}>
          GitHub <ArrowUpRight size={16} />
        </a>
      </header>
      <div className="docsLayout">
        <nav aria-label="Documentation" className="docsNav">
          {sections.map(([title, links]) => (
            <div key={title}>
              <strong>{title}</strong>
              {links.map(([name, id]) => (
                <a
                  key={id}
                  href={docUrl(id)}
                  aria-current={slug === id ? "page" : undefined}
                >
                  {name}
                </a>
              ))}
            </div>
          ))}
        </nav>
        <main>
          <div className="docsTools">
            <label>
              Docs{" "}
              <select
                aria-label="Choose a page"
                value={slug}
                onChange={(e) => window.location.assign(docUrl(e.target.value))}
              >
                {sections.map(([title, links]) => (
                  <optgroup key={title} label={title}>
                    {links.map(([name, id]) => (
                      <option key={id} value={id}>
                        {name}
                      </option>
                    ))}
                  </optgroup>
                ))}
              </select>
            </label>
          </div>
          {stableVersion && <p>Stable release · Caelum {stableVersion}</p>}
          <article dangerouslySetInnerHTML={{ __html: html }} />
          <div className="docPager">
            {previous && (
              <a href={docUrl(previous[1])}>
                <ArrowLeft size={16} />
                {previous[0]}
              </a>
            )}
            {next && (
              <a href={docUrl(next[1])}>
                {next[0]}
                <ArrowRight size={16} />
              </a>
            )}
          </div>
        </main>
      </div>
    </div>
  );
}
