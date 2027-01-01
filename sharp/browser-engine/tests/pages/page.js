// What each page prints, which must be the same in this browser as in Chrome.
window.out = [];
window.log = (...parts) => { out.push(parts.map((one) => typeof one === "string" ? one : JSON.stringify(one) ?? String(one)).join(" ")); };
window.box = (...selectors) => {
  for (const selector of selectors) for (const [index, element] of [...document.querySelectorAll(selector)].entries()) {
    const { x, y, width, height } = element.getBoundingClientRect();
    log(selector, index, [x, y, width, height].map((one) => Math.round(one * 2) / 2));
  }
};
