import React, { useEffect, useRef, useState } from "react";
import { Volume2, VolumeX, Play, Pause } from "lucide-react";

function fireflies(canvas) {
  const ctx = canvas.getContext("2d");
  let frame,
    last = 0,
    x = -500,
    y = -500;
  const dots = Array.from(
    { length: canvas.clientWidth < 760 ? 32 : 88 },
    () => ({
      u: Math.random(),
      v: Math.random(),
      phase: Math.random() * 7,
      r: 0.55 + Math.random() * 1.35,
    }),
  );
  function move(e) {
    const rect = canvas.getBoundingClientRect();
    x = e.clientX - rect.left;
    y = e.clientY - rect.top;
  }
  function draw(time) {
    frame = requestAnimationFrame(draw);
    if (time - last < 32) return;
    last = time;
    const w = canvas.clientWidth,
      h = canvas.clientHeight;
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
    }
    ctx.clearRect(0, 0, w, h);
    const t = time / 1000;
    for (const d of dots) {
      const a = t + d.phase;
      const px = d.u * w + Math.sin(a * 0.7) * 16,
        py = d.v * h + Math.cos(a * 0.5) * 22;
      const pull = Math.max(0, 1 - Math.hypot(px - x, py - y) / 190);
      ctx.globalAlpha = 0.44 + 0.34 * Math.sin(a * 1.3) + pull * 0.2;
      ctx.fillStyle = py > h * 0.64 ? "#ffdc84" : "#cffbea";
      ctx.shadowColor = ctx.fillStyle;
      ctx.shadowBlur = 6;
      ctx.beginPath();
      ctx.arc(
        px + (x - px) * pull * 0.55,
        py + (y - py) * pull * 0.55,
        d.r + pull * 2,
        0,
        Math.PI * 2,
      );
      ctx.fill();
    }
  }
  window.addEventListener("pointermove", move);
  frame = requestAnimationFrame(draw);
  return () => {
    cancelAnimationFrame(frame);
    window.removeEventListener("pointermove", move);
  };
}

// Low, slowly shifting filtered noise for an optional lakeshore sound.
function water() {
  const audio = new AudioContext();
  const buffer = audio.createBuffer(1, audio.sampleRate * 6, audio.sampleRate);
  const samples = buffer.getChannelData(0);
  for (let i = 0; i < samples.length; i++) samples[i] = Math.random() * 2 - 1;
  const source = audio.createBufferSource(),
    filter = audio.createBiquadFilter(),
    gain = audio.createGain();
  source.buffer = buffer;
  source.loop = true;
  filter.frequency.value = 490;
  const swell = audio.createOscillator(),
    depth = audio.createGain();
  swell.frequency.value = 0.13;
  depth.gain.value = 210;
  swell.connect(depth).connect(filter.frequency);
  gain.gain.value = 0;
  gain.gain.linearRampToValueAtTime(0.14, audio.currentTime + 1);
  source.connect(filter).connect(gain).connect(audio.destination);
  source.start();
  swell.start();
  return audio;
}

export default function Scene() {
  const canvas = useRef(null),
    audio = useRef(null);
  const [motion, toggle] = useState(
    () => !matchMedia("(prefers-reduced-motion: reduce)").matches,
  );
  const [visible, show] = useState(true);
  const [sound, listen] = useState(false);
  useEffect(() => {
    const observer = new IntersectionObserver(([entry]) =>
      show(entry.isIntersecting),
    );
    observer.observe(canvas.current);
    return () => {
      observer.disconnect();
      audio.current?.close();
    };
  }, []);
  useEffect(() => {
    if (motion && visible) return fireflies(canvas.current);
  }, [motion, visible]);
  function switchSound() {
    if (sound) {
      audio.current.close();
      audio.current = null;
    } else audio.current = water();
    listen(!sound);
  }
  return (
    <>
      <canvas aria-hidden="true" ref={canvas} />
      <div className="sceneControls">
        <button
          aria-label="Lake sounds"
          aria-pressed={sound}
          onClick={switchSound}
        >
          {sound ? <Volume2 /> : <VolumeX />}
        </button>
        <button
          aria-label={motion ? "Pause fireflies" : "Animate fireflies"}
          onClick={() => toggle(!motion)}
        >
          {motion ? <Pause /> : <Play />}
        </button>
      </div>
    </>
  );
}
