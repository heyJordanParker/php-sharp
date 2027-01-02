<script>
  const adjectives = ['pretty', 'large', 'big', 'small', 'tall', 'short', 'long', 'handsome'];
  const colors = ['red', 'yellow', 'blue', 'green', 'pink', 'brown', 'purple'];
  const nouns = ['table', 'chair', 'house', 'bbq', 'desk', 'car', 'pony', 'cookie', 'sandwich'];
  const from = (first, count) =>
    Array.from({ length: count }, (_, at) => {
      const id = first + at;
      return { id, label: `${adjectives[id % 8]} ${colors[id % 7]} ${nouns[id % 9]}` };
    });

  let rows = $state.raw([]);
  let selected = $state.raw(0);

  const change = () => (rows = rows.map((row, at) => (at % 10 ? row : { id: row.id, label: `${row.label} !!!` })));
  const swap = () => {
    const swapped = [...rows];
    [swapped[1], swapped[998]] = [rows[998], rows[1]];
    rows = swapped;
  };
</script>

<button id="create" onclick={() => (rows = from(1, 1000))}>Create 1,000 rows</button>
<button id="replace" onclick={() => (rows = from(1001, 1000))}>Replace all rows</button>
<button id="update" onclick={change}>Update every 10th row</button>
<button id="swap" onclick={swap}>Swap two rows</button>
<button id="append" onclick={() => (rows = [...rows, ...from(20001, 1000)])}>Append 1,000 rows</button>
<button id="many" onclick={() => (rows = from(30001, 10000))}>Create 10,000 rows</button>
<button id="clear" onclick={() => (rows = [])}>Clear</button>
<table><tbody>
  {#each rows as row (row.id)}
    <tr class={selected === row.id ? 'danger' : ''}><td>{row.id}</td><td><a class="select" onclick={() => (selected = row.id)}>{row.label}</a></td><td><a class="remove" onclick={() => (rows = rows.filter((other) => other.id !== row.id))}>x</a></td></tr>
  {/each}
</tbody></table>
