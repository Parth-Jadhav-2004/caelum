import React, { useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import * as Accordion from "@radix-ui/react-accordion";
import {
  ArrowUpRight,
  CirclePlay,
  Mail,
  MessageSquare,
  NotebookPen,
  Plus,
  Play,
  RotateCcw,
  Mic,
  ChevronDown,
} from "lucide-react";
import mark from "./mark.svg";
import github from "./media/github.svg";
import Installer from "./Download";
import Scene from "./Scene";
import "./style.css";

const repo = "https://github.com/Parth-Jadhav-2004/caelum";
const examples = [
  [
    "Message",
    MessageSquare,
    "hey Sam um let’s meet at the lake around six",
    "Hey Sam, let’s meet at the lake around six.",
  ],
  [
    "Email",
    Mail,
    "hi Mina thanks for the edits I’ll send the draft tonight",
    "Hi Mina, thanks for the edits. I’ll send the draft tonight.",
  ],
  [
    "Note",
    NotebookPen,
    "remember to pack the camera and uh a spare battery",
    "Remember to pack the camera and a spare battery.",
  ],
];
function Demo() {
  const [index, select] = useState(0);
  const [step, set] = useState(0);
  const [, , raw, clean] = examples[index];
  const words = raw.split(" ");
  const playing = step > 0 && step <= words.length;
  const done = step > words.length;
  useEffect(() => {
    if (!playing) return;
    const timer = setTimeout(() => set((s) => s + 1), 340);
    return () => clearTimeout(timer);
  }, [playing, step]);
  return (
    <section id="demo" className="wrap demo">
      <div>
        <h2>
          From speech
          <br />
          to <em>text.</em>
        </h2>
        <p>
          Run a sample to see how Caelum cleans up your words. Your mic stays
          off.
        </p>
        <div className="tabs">
          {examples.map(([name, Icon], i) => (
            <button
              key={name}
              onClick={() => {
                select(i);
                set(0);
              }}
              aria-pressed={i === index}
            >
              <Icon size={16} />
              {name}
            </button>
          ))}
        </div>
      </div>
      <div className="sample">
        <div className="spoken">
          <Mic size={18} />
          <span>
            {words.map((word, i) => (
              <span key={i} className={i < step ? "lit" : ""}>
                {word}{" "}
              </span>
            ))}
          </span>
        </div>
        <div className="result" aria-live="polite">
          {playing ? "Listening…" : clean}
        </div>
        <div className="player">
          <button className="btn primary" onClick={() => set(playing ? 0 : 1)}>
            {playing || done ? <RotateCcw size={16} /> : <Play size={16} />}
            {playing ? "Reset" : done ? "Replay" : "Run demo"}
          </button>
          <div className="bars" aria-hidden="true">
            {Array.from({ length: 56 }, (_, i) => (
              <i
                key={i}
                style={{
                  height:
                    5 + Math.abs(Math.sin(i * 15) * Math.cos(i * 0.24)) * 33,
                  background:
                    i / 56 < step / words.length ? "var(--mint)" : undefined,
                }}
              />
            ))}
          </div>
        </div>
      </div>
    </section>
  );
}
const questions = [
  [
    "Where can I dictate?",
    "Focus a text field in a supported desktop app, then use your recording shortcut. Caelum inserts the finished text where you started.",
  ],
  [
    "Can I use it offline?",
    "Yes. Download a local speech model once and choose local dictation. Your audio stays on your computer. Online dictation sends audio to the provider you select.",
  ],
  [
    "Is Caelum free?",
    "Caelum is free and open source. If you connect a paid online provider, its usage fees apply.",
  ],
  [
    "Which systems are supported?",
    "Caelum runs on Windows and Linux on x86-64. Open Download to see available installers.",
  ],
];
function FAQ() {
  return (
    <section className="wrap faq" id="faq">
      <h2>Questions</h2>
      <Accordion.Root type="single" collapsible>
        {questions.map(([q, a]) => (
          <Accordion.Item key={q} value={q}>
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
    <a className="brand" href="#home">
      <img src={mark} alt="" />
      Caelum
    </a>
  );
}
function App() {
  return (
    <>
      <main>
        <section className="hero" id="home">
          <Scene />
          <header className="wrap">
            <Brand />
            <nav>
              <a href="#demo">Demo</a>
              <a href="#faq">FAQ</a>
              <a href={repo + "/releases"}>Releases</a>
            </nav>
            <a aria-label="GitHub" className="github" href={repo}>
              <img src={github} alt="" />
              GitHub
              <ArrowUpRight size={16} />
            </a>
          </header>
          <div className="wrap intro">
            <h1>
              Your voice,
              <br />
              <em>written.</em>
            </h1>
            <p>
              Turn speech into text in the apps you use.
              <br />
              Free, open source, and available offline.
            </p>
            <div className="actions">
              <Installer>Download Caelum</Installer>
              <a className="btn secondary" href="#demo">
                <CirclePlay size={20} />
                See it in action
              </a>
            </div>
            <small>For Windows and Linux</small>
          </div>
          <a className="down" href="#demo" aria-label="Scroll to demo">
            <ChevronDown />
          </a>
        </section>
        <Demo />
        <FAQ />
      </main>
      <footer className="wrap">
        <Brand />
        <Installer>Download Caelum</Installer>
      </footer>
    </>
  );
}
createRoot(document.getElementById("root")).render(<App />);
