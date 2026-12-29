import "@fontsource/jetbrains-mono/latin-400.css";
import "@fontsource/jetbrains-mono/latin-600.css";
import "@fontsource/space-grotesk/latin-600.css";
import "./style.css";
import live from "../../results/live.json";
import { startChart } from "./chart.ts";
import { loadEngine } from "./engine.ts";
import { byId, startPlayground } from "./playground.ts";

async function json(path: string) {
  const res = await fetch(path);
  if (!res.ok) throw new Error(`${path} answered ${res.status}`);
  return res.json();
}

async function start() {
  const [engine, samples, bench] = await Promise.all([
    loadEngine(),
    json("/samples/index.json"),
    json("/samples/bench.json"),
  ]);
  startPlayground(engine, samples);
  startChart(live, bench);
  document.documentElement.dataset.ready = "true";
}

start().catch((e: unknown) => {
  console.error(e);
  byId("problem").textContent = "The engine did not load. Reload the page to try again.";
});
