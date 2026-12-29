// Keeps old tool names working for agents while they migrate. See "Migrations" in the README.
// <script src="/aether-shim.js" data-versions="3"></script>, before the scripts that register tools.
(() => {
  const host = globalThis.toolManager ?? document.modelContext ?? navigator.modelContext;
  if (typeof host?.registerTool !== "function") return;
  const { contract = "/.well-known/agent-contract.json", versions = "3" } =
    document.currentScript?.dataset ?? {};
  const register = host.registerTool.bind(host);
  const tools = new Map();
  const names = new Set();
  const aliases = [];

  const mapped = (input, map) =>
    Object.fromEntries(Object.entries(input ?? {}).map(([k, v]) => [Object.hasOwn(map, k) ? map[k] : k, v]));

  const submit = (form, input) => {
    for (const el of form.elements) {
      if (!Object.hasOwn(input, el.name)) continue;
      const value = input[el.name];
      const list = [value].flat().map(String);
      if (el.type === "radio") el.checked = list.includes(el.value);
      else if (el.type === "checkbox") el.checked = value === true || list.includes(el.value);
      else if (el.multiple && el.options) for (const o of el.options) o.selected = list.includes(o.value);
      else el.value = String(value);
      for (const type of ["input", "change"]) el.dispatchEvent(new Event(type, { bubbles: true }));
    }
    if (form.hasAttribute("toolautosubmit")) {
      form.requestSubmit();
      return "The form was sent.";
    }
    form.querySelector("button:not([type=button]),[type=submit]")?.focus();
    return "The form is filled in. Ask the visitor to check it and send it.";
  };

  const add = () => {
    for (const { old, name, map, tool } of aliases) {
      const form = [...document.forms].find((f) => f.getAttribute("toolname") === name);
      const target = tools.get(name);
      if (names.has(old) || !(form || target)) continue;
      names.add(old);
      const description = `Deprecated: use ${name}. ${tool.description}`;
      const { inputSchema } = tool;
      const execute = (input, ...rest) => {
        const next = mapped(input, map);
        return target ? target.tool.execute(next, ...rest) : submit(form, next);
      };
      const shape = { name: old, description, inputSchema, execute };
      shape.naturalLanguageProperties = { description, inputSchema };
      new Promise((ok) => ok(register(shape, target?.options))).catch(() => names.delete(old));
    }
  };

  host.registerTool = (tool, options) => {
    names.add(tool.name);
    tools.set(tool.name, { tool, options });
    options?.signal?.addEventListener("abort", () => {
      tools.delete(tool.name);
      for (const n of [tool.name, ...aliases.filter((a) => a.name === tool.name).map((a) => a.old)])
        names.delete(n);
    });
    const done = register(tool, options);
    add();
    return done;
  };

  const plan = ({ tools: now, migrations, history = [] }) => {
    const steps = [migrations];
    for (const release of history.slice(0, Number(versions))) {
      for (const [old, tool] of Object.entries(release.tools)) {
        let name = old;
        const map = {};
        for (const step of steps.toReversed()) {
          name = step?.rename?.[name] ?? name;
          const next = step?.param_map?.[name] ?? {};
          for (const p of Object.keys(tool.inputSchema.properties)) map[p] = next[map[p] ?? p] ?? map[p] ?? p;
        }
        if (!now[old] && now[name] && !aliases.some((a) => a.old === old))
          aliases.push({ old, name, map, tool });
      }
      steps.push(release.migrations);
    }
    add();
  };

  fetch(contract)
    .then((r) => r.json())
    .then((c) => {
      if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", () => plan(c));
      else plan(c);
    })
    .catch(() => {});
})();
