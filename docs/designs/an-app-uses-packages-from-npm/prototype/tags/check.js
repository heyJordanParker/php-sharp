import { place } from "./src/host.js";
const settle = () => new Promise((done) => setTimeout(done, 80));
const report = {};
for (const need of ["react", "svelte", "vue", "solid-js"]) {
  const { draw, tags } = await import(`./out/${need}.js`);
  for (const [from, Component] of Object.entries(tags)) {
    const element = document.body.appendChild(document.createElement("div"));
    if (from === "react-day-picker") { let day; place(element, draw, Component).update({ mode: "single", defaultMonth: new Date(2026, 11, 1), onSelect: (d) => (day = d) }); await settle(); [...element.querySelectorAll("button")].find((b) => b.textContent.trim() === "24").click(); await settle(); report[from] = day.toDateString(); continue; }
    let count = 1; const placed = place(element, draw, Component); const onPick = (next) => { count = next; placed.update({ label: need, count, onPick }); }; placed.update({ label: need, count, onPick }); await settle();
    element.querySelector("button").click(); await settle(); element.querySelector("button").click(); await settle(); const after = element.textContent; placed.remove(); await settle(); report[from] = [after, "removed: " + JSON.stringify(element.textContent)];
  }
}
globalThis.report = report; document.title = "done";
