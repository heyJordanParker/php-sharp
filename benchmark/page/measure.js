// The operations of js-framework-benchmark on the table of the page: from the click until the browser laid the page out.
// Each is the median of 15 runs in milliseconds, after 5 that count for nothing.
//
// `sharp publish` here gives the page of PHP#. Svelte's is svelte/App.svelte, compiled with esbuild-svelte and minified,
// as public/svelte.js, which a page public/svelte.html with nothing else in it loads. Run this script in each.
(async () => {
  const click = (selector) => document.querySelector(selector).click();
  const settled = async () => {
    for (let turn = 0; turn < 5; turn++) await null;
    return document.body.offsetHeight;
  };
  const rows = (count) => {
    const found = document.querySelectorAll('tbody tr').length;
    if (found !== count) throw new Error(`The table has ${found} rows, not ${count}.`);
  };
  const filled = ['#clear', '#create'];
  const operations = [
    ['create 1,000 rows', ['#clear'], '#create', 1000],
    ['replace 1,000 rows', filled, '#replace', 1000],
    ['change every 10th row', filled, '#update', 1000],
    ['select a row', [...filled, 'tr:nth-child(5) .select'], 'tr:nth-child(6) .select', 1000],
    ['swap two rows', filled, '#swap', 1000],
    ['remove a row', filled, 'tr:nth-child(5) .remove', 999],
    ['append 1,000 rows', filled, '#append', 2000],
    ['create 10,000 rows', ['#clear'], '#many', 10000],
    ['clear 1,000 rows', filled, '#clear', 0],
  ];
  const report = {};
  for (const [name, before, does, count] of operations) {
    const times = [];
    for (let run = 0; run < 20; run++) {
      for (const first of before) click(first), await settled();
      await new Promise((next) => setTimeout(next, 5));
      const started = performance.now();
      click(does);
      await settled();
      if (run >= 5) times.push(performance.now() - started);
      rows(count);
    }
    report[name] = +times.sort((one, other) => one - other)[7].toFixed(2);
  }
  return JSON.stringify(report);
})();
