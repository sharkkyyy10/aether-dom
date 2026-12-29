import "@fontsource/jetbrains-mono/latin-400.css";
import "@fontsource/jetbrains-mono/latin-600.css";
import "@fontsource/space-grotesk/latin-600.css";
import "./style.css";
import live from "../../results/live.json";
import { startChart } from "./chart.ts";
import { startContract } from "./contract.ts";
import { loadEngine } from "./engine.ts";
import { byId, startPlayground } from "./playground.ts";
import { startSeal } from "./seal.ts";
import { startTimeline } from "./timeline.ts";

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
  startSeal(engine);
  startPlayground(engine, samples);
  startContract(engine);
  startChart(live, bench);
  if (__MOONSHOT__) startTimeline(await json("/samples/northkiln/.well-known/agent-contract.json"));
  document.documentElement.dataset.ready = "true";
}

start().catch((e: unknown) => {
  console.error(e);
  byId("problem").textContent = "The engine did not load. Reload the page to try again.";
});
