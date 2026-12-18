import { Primitive } from "@radix-ui/react-primitive";
import * as Accordion from "@radix-ui/react-accordion";
import {
  ArrowUpRight,
  ArrowUp,
  CirclePlay,
  Plus,
  ChevronDown,
} from "lucide-react";
import Installer, { stableVersion, nativeDesktop } from "./Download";
import Scene from "./Scene";
import Demo from "./Demo";

import { repo, newTab, sections, docUrl } from "./navigation";
const groups = [
  {
    title: "Cloud dictation",
    art: "waves",
    description:
      "Use your provider\u2019s API key to transcribe speech and optionally clean up the text.",
    items: [
      ["Whisper Large V3 Turbo", "Transcription"],
      ["Whisper Large V3", "Transcription"],
      ["GPT-OSS 20B", "Cleanup"],
      ["GPT-OSS 120B", "Cleanup"],
    ],
  },
  {
    title: "On-device dictation",
    art: "peaks",
    description:
      "Download once and dictate offline. Your audio stays on your computer.",
    items: [
      ["Parakeet v3", "25 languages"],
      ...(!nativeDesktop ? [["Parakeet 110M", "English"]] : []),
      ["Cohere Transcribe 2 Nano", "14 languages"],
      ...(!nativeDesktop ? [["Whisper Turbo", "99 languages"]] : []),
    ],
  },
];
function ModelArtwork({ art }) {
  const peaks = art === "peaks";
  return (
    <svg
      aria-hidden="true"
      viewBox="0 0 340 114"
      preserveAspectRatio="none"
      fill="none"
      stroke="currentColor"
      strokeLinecap="round"
      strokeWidth={peaks ? 1.1 : 1.35}
      strokeDasharray={peaks ? "1 2.5" : "0.1 3.3"}
    >
      {Array.from({ length: 34 }, (_, n) => {
        const d = peaks
          ? [
              "M-5",
              92 + n,
              "L",
              85 + n * 1.2,
              40 + n * 1.6,
              "L",
              121 + n * 1.4,
              58 + n * 1.3,
              "L",
              204 + n * 0.75,
              11 + n * 2.4,
              "L350",
              80 + n * 1.4,
            ]
          : [
              "M-10",
              53 + n * 1.9,
              "C80",
              -31 + n * 3.2,
              120,
              140 - n * 1.7,
              200,
              58 + n * 1.6,
              "S310",
              -3 + n * 3.3,
              370,
              61 + n * 1.4,
            ];
        return <path key={n} d={d.join(" ")} opacity={0.92 - n * 0.023} />;
      })}
    </svg>
  );
}
function ModelCard({ group: { title, art, description, items } }) {
  return (
    <article className="modelCard">
      <ModelArtwork art={art} />
      <h2>{title}</h2>
      <p>{description}</p>
      <dl>
        {items.map(([name, detail]) => (
          <div key={name}>
            <dt>{name}</dt>
            <dd>{detail}</dd>
          </div>
        ))}
      </dl>
    </article>
  );
}
function Models() {
  return (
    <section id="models" aria-label="Supported models" className="wrap models">
      {groups.map((group) => (
        <ModelCard key={group.title} group={group} />
      ))}
    </section>
  );
}
const questions = [
  [
    "How do I dictate in an app?",
    "Click where you want the text to appear. In hold mode, hold your recording shortcut while you speak, then release it. Caelum inserts the finished text in the original field so you can review it before sending.",
  ],
  [
    "What if I switch windows?",
    "Return to the original field within 60 seconds of transcription finishing. Press Escape to cancel the wait. If insertion fails, open View transcript on Home.",
  ],
  [
    "Can I dictate offline?",
    "Yes. Download a speech model in " + (nativeDesktop ? "Models" : "Settings") + ", select local dictation and leave online fallback off. You can then disconnect from the internet and dictate with that model.",
  ],
  [
    "Which model should I choose?",
    nativeDesktop ? "Parakeet v3 covers 25 languages. Check Models for other language options." : "Parakeet v3 supports English and 24 other European languages. For English on a computer with less memory, try Parakeet 110M. Whisper Turbo covers 99 languages but needs a larger download.",
  ],
  [
    "Do I need an API key?",
    "Caelum is free and open source. Local dictation needs no account or API key. For online dictation, add your provider\u2019s key in " + (nativeDesktop ? "Models" : "Settings") + ". Your provider\u2019s usage limits and fees apply.",
  ],
  [
    "Which shortcuts can I use?",
    "Caelum runs on x86-64 Windows and Linux. The default shortcut is Ctrl + Win on Windows and Ctrl + Super on native Hyprland. On GNOME and KDE, start with Super + Alt + V. You can change the shortcut in Settings.",
  ],
];
function FAQ() {
  return (
    <section className="wrap faq" id="faq">
      <h2>FAQs</h2>
      <Accordion.Root type="single" collapsible>
        {questions.map(([q, a]) => (
          <Accordion.Item key={q} value={q} className="question">
            <Accordion.Header>
              <Accordion.Trigger>
                {q}
                <Plus size={19} />
              </Accordion.Trigger>
            </Accordion.Header>
            <Accordion.Content>
              <p>{a}</p>
            </Accordion.Content>
          </Accordion.Item>
        ))}
      </Accordion.Root>
    </section>
  );
}
function Brand() {
  return (
    <Primitive.a className="brand" href="#home">
      <img src="/mark.svg" alt="" />
      Caelum
    </Primitive.a>
  );
}
const footerGroups = [
  [
    "Product",
    [
      ["Demo", "#demo"],
      ["Models", "#models"],
      ["FAQs", "#faq"],
      ["Releases", repo + "/releases"],
    ],
  ],
  ...sections.map(([title, pages]) => {
    const links = pages.map(([name, slug]) => [name, docUrl(slug)]);
    if (title === "Project") links.push(["Report an issue", repo + "/issues"]);
    return [title, links];
  }),
];
export default function App() {
  return (
    <>
      <main>
        <section className="hero" id="home">
          <Scene />
          <header className="wrap">
            <Brand />
            <nav>
              <Primitive.a href="#demo">Demo</Primitive.a>
              <Primitive.a href="#models">Models</Primitive.a>
              <Primitive.a href="#faq">FAQs</Primitive.a>
              <Primitive.a href={docUrl("")}>Docs</Primitive.a>
              <Primitive.a {...newTab} href={repo + "/releases"}>
                Releases
              </Primitive.a>
            </nav>
            <Primitive.a
              aria-label="GitHub"
              className="github"
              {...newTab}
              href={repo}
            >
              <img src="/github.svg" alt="" />
              GitHub
              <ArrowUpRight size={16} />
            </Primitive.a>
          </header>
          <div className="wrap intro">
            <h1>
              Speak freely.
              <br />
              <em>Type less.</em>
            </h1>
            <p>
              Caelum turns speech into text in your apps.
              <br />
              Free, open source, and yours to run offline.
            </p>
            <div className="actions">
              <Installer>Download Caelum{stableVersion && " " + stableVersion}</Installer>
              <Primitive.a className="btn secondary" href="#demo">
                <CirclePlay size={20} />
                Watch demo
              </Primitive.a>
            </div>
            <small>For Windows and Linux</small>
          </div>
          <Primitive.a
            className="down"
            href="#demo"
            aria-label="Scroll to demo"
          >
            <ChevronDown />
          </Primitive.a>
        </section>
        <Demo />
        <Models />
        <FAQ />
      </main>
      <footer>
        <div className="footerMain">
          <div id="about">
            <Brand />
            <p>
              Free, open-source voice dictation for Windows and Linux. Write in
              the apps you already use.
            </p>
            <a {...newTab} href={repo} aria-label="Caelum on GitHub">
              <img width="20" src="/github.svg" alt="" />
            </a>
          </div>
          {footerGroups.map(([title, links]) => (
            <nav key={title} aria-label={title}>
              <strong>{title}</strong>
              {links.map(([label, url]) => (
                <a
                  key={label}
                  href={url}
                  {...(url.startsWith(repo) ? newTab : {})}
                >
                  {label}
                </a>
              ))}
            </nav>
          ))}
        </div>
        <div className="footerBottom">
          <span>&copy; {new Date().getFullYear()} Caelum contributors</span>
          <a href="#home">
            Back to top <ArrowUp size={16} />
          </a>
        </div>
        <div className="wordmark" aria-hidden="true">
          Caelum
        </div>
      </footer>
    </>
  );
}
