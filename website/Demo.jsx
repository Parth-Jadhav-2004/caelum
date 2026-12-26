import { Chat, Notes } from "./Workspaces";
import { useEffect, useRef, useState } from "react";
import * as ToggleGroup from "@radix-ui/react-toggle-group";
import { Hash, Mail, FileText } from "lucide-react";
import gmail from "./public/gmail.webp";
import macbook from "./public/macbook.webp";

const apps = [
  {
    name: "Slack",
    Preview: Chat,
    icon: Hash,
    text: "I can share the roadmap with Sam.",
  },
  {
    name: "Gmail",
    icon: Mail,
    text: "Hi Sam, I\u2019ve attached the slides for our meeting tomorrow.",
  },
  {
    name: "Notion",
    Preview: Notes,
    icon: FileText,
    text: "Collect feedback from the team before Friday.",
  },
];

// Simulated 20 ms audio blocks, with the gain and bar response of audio.rs and ui/pill.rs.
const speech = [
  0.3, 0.95, 0.17, 0.63, 0, 0, 0.48, 0.8, 0.16, 0.9, 0.23, 0.45, 0, 0, 0, 0.75,
  0.2, 0.97, 0.4, 0.04,
];
function Meter({ phase }) {
  const meter = useRef(null);
  useEffect(() => {
    const bars = Array.from(meter.current.children);
    const levels = Array(13).fill(0);
    let frame,
      block = 0,
      previous = performance.now(),
      start = previous;
    function draw(now) {
      const elapsed = now - start;
      const dt = Math.max(0, now - previous);
      previous = now;
      while (phase === "listening" && block * 20 < elapsed) {
        const energy = speech[Math.floor(block / 4) % speech.length];
        const old = levels[12];
        levels.shift();
        levels.push(
          old +
            (energy - old) * (1 - Math.exp(-20 / (energy > old ? 40 : 180))),
        );
        block++;
      }
      let moving = false;
      bars.forEach((bar, i) => {
        const target = phase === "starting" ? 6 : 5 + 19 * levels[i];
        const height = bar.height.baseVal.value;
        const next =
          target +
          (height - target) * Math.exp(-dt / (target > height ? 35 : 75));
        const settled = Math.abs(next - target) < 0.1;
        moving ||= !settled;
        bar.setAttribute("height", settled ? target : next);
        bar.setAttribute("y", 18 - (settled ? target : next) / 2);
      });
      if (moving || phase === "listening") frame = requestAnimationFrame(draw);
    }
    frame = requestAnimationFrame(draw);
    return () => cancelAnimationFrame(frame);
  }, [phase]);
  return (
    <svg ref={meter} className="meter" viewBox="0 0 120 36" aria-hidden="true">
      {Array.from({ length: 13 }, (_, i) => (
        <rect key={i} x={9.5 + i * 8} y="15.5" width="5" height="5" rx="2.5" />
      ))}
    </svg>
  );
}

function Email({ children }) {
  return (
    <>
      <img src={gmail.src} alt="" />
      {children}
    </>
  );
}
function Screen({ app }) {
  const Preview = app.Preview || Email;
  const screen = useRef(null);
  const [phase, setPhase] = useState("inserted");
  useEffect(() => {
    const reduced = matchMedia("(prefers-reduced-motion: reduce)");
    let visible = false;
    let timer;
    function sync() {
      clearTimeout(timer);
      if (reduced.matches || !visible || document.hidden) {
        setPhase("inserted");
        return;
      }
      const cycle = [
        ["ready", 750],
        ["starting", 140],
        ["listening", app.text.split(" ").length * 370],
        ["released", 550],
        ["inserted", 3400],
      ];
      function advance(index) {
        const [phase, duration] = cycle[index];
        setPhase(phase);
        timer = setTimeout(() => advance((index + 1) % cycle.length), duration);
      }
      advance(0);
    }
    const observer = new IntersectionObserver(
      ([entry]) => {
        visible = entry.intersectionRatio >= 0.5;
        sync();
      },
      { threshold: 0.5 },
    );
    observer.observe(screen.current);
    reduced.addEventListener("change", sync);
    document.addEventListener("visibilitychange", sync);
    return () => {
      clearTimeout(timer);
      observer.disconnect();
      reduced.removeEventListener("change", sync);
      document.removeEventListener("visibilitychange", sync);
    };
  }, [app]);
  return (
    <div ref={screen} className="laptop">
      <div className="lid" aria-hidden="true">
        <img
          className="frame"
          src={macbook.src}
          width="2400"
          height="1720"
          alt=""
        />
        <div className={"display " + app.name} data-phase={phase}>
          <div className="appWindow">
            <Preview>
              <div className="field">
                {phase === "inserted" && app.text}
                <i />
              </div>
            </Preview>
          </div>
          <div className="voice">
            <div className="keys">
              <kbd>Ctrl</kbd>
              <kbd>Win</kbd>
            </div>
            {(phase === "starting" || phase === "listening") && (
              <Meter phase={phase} />
            )}
          </div>
        </div>
      </div>
      <div className="frontEdge" aria-hidden="true" />
      <span className="sr-only">
        Hold Ctrl and Win to speak. Release to insert “{app.text}” into{" "}
        {app.name}.
      </span>
    </div>
  );
}

export default function Demo() {
  const [app, setApp] = useState(apps[0]);
  return (
    <section id="demo" aria-label="Dictation examples" className="wrap demo">
      <ToggleGroup.Root
        type="single"
        aria-label="Choose an app"
        className="tabs"
        value={app.name}
        onValueChange={(name) => {
          if (name) setApp(apps.find((item) => item.name === name));
        }}
      >
        {apps.map(({ name, icon: Icon }) => (
          <ToggleGroup.Item key={name} value={name}>
            <Icon size={17} />
            {name}
          </ToggleGroup.Item>
        ))}
      </ToggleGroup.Root>
      <Screen key={app.name} app={app} />
    </section>
  );
}
