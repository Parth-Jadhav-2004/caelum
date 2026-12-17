import React, { useEffect, useState } from "react";
import { Primitive } from "@radix-ui/react-primitive";
import * as ToggleGroup from "@radix-ui/react-toggle-group";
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

import Installer from "./Download";
import Scene from "./Scene";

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
        <ToggleGroup.Root
          type="single"
          aria-label="Sample"
          className="tabs"
          value={String(index)}
          onValueChange={(value) => {
            if (value) {
              select(Number(value));
              set(0);
            }
          }}
        >
          {examples.map(([name, Icon], i) => (
            <ToggleGroup.Item key={name} value={String(i)}>
              <Icon size={16} />
              {name}
            </ToggleGroup.Item>
          ))}
        </ToggleGroup.Root>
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
          <Primitive.button
            className="btn primary"
            onClick={() => set(playing ? 0 : 1)}
          >
            {playing || done ? <RotateCcw size={16} /> : <Play size={16} />}
            {playing ? "Reset" : done ? "Replay" : "Run demo"}
          </Primitive.button>
          <div className="bars" aria-hidden="true">
            {Array.from({ length: 56 }, (_, i) => (
              <i
                key={i}
                style={{
                  height:
                    5 +
                    Math.round(
                      Math.abs(Math.sin(i * 15) * Math.cos(i * 0.24)) * 33,
                    ),
                  background:
                    i / 56 < step / words.length ? "var(--white)" : undefined,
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
    <Primitive.a className="brand" href="#home">
      <img src="/caelum/mark.svg" alt="" />
      Caelum
    </Primitive.a>
  );
}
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
              <Primitive.a href="#faq">FAQ</Primitive.a>
              <Primitive.a href={repo + "/releases"}>Releases</Primitive.a>
            </nav>
            <Primitive.a aria-label="GitHub" className="github" href={repo}>
              <img src="/caelum/github.svg" alt="" />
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
              <Installer>Download Caelum</Installer>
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
        <FAQ />
      </main>
      <footer className="wrap">
        <Brand />
        <Installer>Download Caelum</Installer>
      </footer>
    </>
  );
}
