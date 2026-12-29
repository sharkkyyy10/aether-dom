// The published versions of a sample site: one lane per tool, with an arrow where a tool or one of its
// parameters got another name.
import { advice, type Migrations } from "./contract.ts";
import { byId } from "./playground.ts";

interface Release {
  version: string;
  tools: Record<string, unknown>;
  migrations?: Migrations;
}

const STEP = 172;
const LANE = 56;
const LEFT = 24;
const TOP = 56;

const svg = (tag: string, attributes: Record<string, string | number>, text = "") => {
  const node = document.createElementNS("http://www.w3.org/2000/svg", tag);
  for (const [k, v] of Object.entries(attributes)) node.setAttribute(k, String(v));
  node.textContent = text;
  return node;
};

export function startTimeline(current: Release & { history: Release[] }): void {
  const releases = [current, ...current.history].reverse();
  // Name of each lane's tool per version, `undefined` where it does not exist.
  const lanes: (string | undefined)[][] = [];
  releases.forEach((r, column) => {
    const known = new Set<string>();
    for (const lane of lanes) {
      const old = lane[column - 1];
      const name = old && (r.migrations?.rename[old] ?? old);
      lane[column] = name && name in r.tools ? name : undefined;
      if (lane[column]) known.add(lane[column]);
    }
    for (const name of Object.keys(r.tools)) {
      if (known.has(name)) continue;
      const lane: (string | undefined)[] = Array(column).fill(undefined);
      lane[column] = name;
      lanes.push(lane);
    }
  });
  const x = (column: number) => LEFT + column * STEP;
  const y = (lane: number) => TOP + 24 + lane * LANE;
  const width = x(releases.length - 1) + STEP;
  const drawing = svg("svg", {
    viewBox: `0 0 ${width} ${y(lanes.length - 1) + 32}`,
    role: "img",
    "aria-label": "Tools of a sample site over five contract versions. The list below says the same.",
  });
  const marker = svg("marker", {
    id: "arrow",
    viewBox: "0 0 8 8",
    refX: 7,
    refY: 4,
    markerWidth: 8,
    markerHeight: 8,
    markerUnits: "userSpaceOnUse",
    orient: "auto",
  });
  marker.append(svg("path", { d: "M0 0L8 4L0 8z", class: "head" }));
  const defs = svg("defs", {});
  defs.append(marker);
  drawing.append(defs);
  releases.forEach((r, column) => {
    drawing.append(svg("text", { x: x(column), y: 24, class: "name" }, r.version));
  });
  lanes.forEach((lane, row) => {
    lane.forEach((name, column) => {
      const [cx, cy] = [x(column) + 6, y(row)];
      const before = lane[column - 1];
      if (!name) {
        if (before) {
          drawing.append(svg("line", { x1: cx - STEP + 8, y1: cy, x2: cx - 8, y2: cy, class: "lane" }));
          drawing.append(
            svg("path", { d: `M${cx - 5} ${cy - 5}l10 10m0-10l-10 10`, class: "end" }),
            svg("text", { x: cx + 12, y: cy + 4 }, "removed"),
          );
        }
        return;
      }
      const params = Object.entries(releases[column]?.migrations?.param_map[name] ?? {});
      const changed = before !== undefined && (before !== name || params.length > 0);
      if (before) {
        drawing.append(
          svg("line", {
            x1: cx - STEP + 8,
            y1: cy,
            x2: cx - 8,
            y2: cy,
            class: changed ? "moved" : "lane",
          }),
        );
      }
      drawing.append(svg("circle", { cx, cy, r: 6, class: "dot" }));
      if (!before || before !== name) {
        drawing.append(svg("text", { x: cx - 6, y: cy - 12, class: "name" }, name));
      }
      if (params.length > 0) {
        const text = params.map(([a, b]) => `${a} to ${b}`).join(", ");
        drawing.append(svg("text", { x: cx - 6, y: cy + 22 }, text));
      }
    });
  });

  const root = byId("timeline");
  const title = document.createElement("h3");
  title.textContent = "Migrations agents can read";
  const text = document.createElement("p");
  text.textContent =
    "A site can publish its last ten versions at /.well-known/agent-contract.json, each breaking one with its migrations. aether-shim.js reads that file and keeps old tool names working for a few versions. This is the history of a sample shop. A renamed parameter only gets an alias when its tool is renamed too.";
  const scroll = document.createElement("div");
  scroll.className = "scroll timeline";
  scroll.tabIndex = 0;
  scroll.setAttribute("role", "region");
  scroll.setAttribute("aria-label", "Version timeline");
  scroll.append(drawing);
  const list = document.createElement("ul");
  list.className = "plain";
  for (const r of releases) {
    if (!r.migrations) continue;
    const gone = r.migrations.removed.map((name) => `${name} was removed.`);
    const item = document.createElement("li");
    item.textContent = `${r.version}: ${[...advice(r.migrations), ...gone].join(" ")}`;
    list.append(item);
  }
  const heading = document.createElement("div");
  heading.className = "timeline";
  heading.append(title, text);
  root.replaceChildren(heading, scroll, list);
}
