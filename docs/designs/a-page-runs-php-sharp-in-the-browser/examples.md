# Specimen Changes: Side-by-Side Comparison (PHP# Shape B vs Svelte 5 / SvelteKit, C# Blazor 10, Rust Leptos, TypeScript React)

Every specimen addition in `design.md` shown on the same real interactive component: **Order search + unpaid filter + optimistic "Mark as paid" button + shared `Picked` cart count + npm chart mount (`@attach`)**.

## 1. PHP# (Shape B: `@client` + `State<T>`/`Computed<T>` + `@await` + `@attach`)
```sharphtml
@client
@import App.Orders.OrderDesk;
@import App.Orders.Picked;

<input @bind=@this.query placeholder="Search orders..." />
<label><input type="checkbox" @bind=@this.unpaidOnly /> Unpaid only</label>
<span>@this.picked.count.value selected</span>

@await (let orders = this.desk.search(this.query.value)) {
    @for (const o of this.shown(orders)) {
        <div @key=@o.id>
            @o.customer — @(o.paid ? "Paid" : "Open")
            @if (!o.paid) {
                <button @onclick=@(() => this.pay(o.id, orders))>Mark as paid</button>
            }
            <button @onclick=@(() => this.picked.toggle(o.id))>Pick</button>
        </div>
    }
} loading {
    <p>Loading...</p>
} catch (Exception e) {
    <p>Failed: @e.message</p>
}

<canvas @attach=@this.mountChart></canvas>

@code {
    [Parameter] internal OrderDesk desk { get; init; }
    [Parameter] internal Picked picked { get; init; }
    private State<string> query = State.of("");
    private State<bool> unpaidOnly = State.of(false);

    private List<Order> shown(List<Order> all) =>
        this.unpaidOnly.value ? all.filter(o => !o.paid) : all;

    private async void pay(int id, State<List<Order>> orders) {
        orders.update(xs => xs.map(o => o.id == id ? o with { paid: true } : o));
        await this.desk.pay(new OrderRoute(id)); // rolls back optimistic update on throw
    }

    private Action mountChart(Element el) => ChartJs.attach(el, this.picked.count);
}
```

## 2. System Precedent: TypeScript — Svelte 5 / SvelteKit
```svelte
<script lang="ts">
  import { picked } from '$lib/picked.svelte';
  let { data } = $props();
  let query = $state('');
  let unpaidOnly = $state(false);
  let orders = $state(data.orders);
  let shown = $derived(unpaidOnly ? orders.filter(o => !o.paid) : orders);

  async function pay(id: number) {
    const prev = orders;
    orders = orders.map(o => o.id === id ? { ...o, paid: true } : o);
    try { await fetch(`/orders/${id}/pay`, { method: 'POST' }); } catch { orders = prev; }
  }
</script>

<input bind:value={query} />
<label><input type="checkbox" bind:checked={unpaidOnly} /> Unpaid only</label>
<span>{picked.count} selected</span>
{#each shown as o (o.id)}
  <div>
    {o.customer} — {o.paid ? 'Paid' : 'Open'}
    {#if !o.paid}<button onclick={() => pay(o.id)}>Mark as paid</button>{/if}
    <button onclick={() => picked.toggle(o.id)}>Pick</button>
  </div>
{/each}
<canvas {@attach (el) => mountChart(el, picked.count)}></canvas>
```

## 3. C# — Blazor 10 (`@rendermode InteractiveWebAssembly`)
```razor
@rendermode InteractiveWebAssembly
@inject OrderDesk Desk
@inject Picked Picked

<input @bind="query" @bind:event="oninput" />
<label><input type="checkbox" @bind="unpaidOnly" /> Unpaid only</label>
<span>@Picked.Count selected</span>

@foreach (var o in orders.Where(o => (!unpaidOnly || !o.Paid) && o.Customer.Contains(query))) {
    <div @key="o.Id">
        @o.Customer — @(o.Paid ? "Paid" : "Open")
        @if (!o.Paid) { <button @onclick="() => Pay(o)">Mark as paid</button> }
        <button @onclick="() => Picked.Toggle(o.Id)">Pick</button>
    </div>
}

@code {
    private string query = "";
    private bool unpaidOnly = false;
    private List<Order> orders = [];

    protected override async Task OnInitializedAsync() => orders = await Desk.SearchAsync("");
    private async Task Pay(Order o) {
        o.Paid = true;
        try { await Desk.PayAsync(o.Id); } catch { o.Paid = false; }
    }
}
```

## 4. Rust — Leptos (Signals in WebAssembly)
```rust
#[component]
pub fn Orders(picked: Picked) -> impl IntoView {
    let query = RwSignal::new(String::new());
    let unpaid_only = RwSignal::new(false);
    let orders = RwSignal::new(Vec::<Order>::new());
    let shown = Memo::new(move |_| {
        orders.get().into_iter()
            .filter(|o| (!unpaid_only.get() || !o.paid) && o.customer.contains(&query.get()))
            .collect::<Vec<_>>()
    });
    let pay = move |id: i64| spawn_local(async move {
        let prev = orders.get_untracked();
        orders.update(|xs| xs.iter_mut().filter(|o| o.id == id).for_each(|o| o.paid = true));
        if pay_order(id).await.is_err() { orders.set(prev); }
    });
    view! {
        <input bind:value=query />
        <label><input type="checkbox" bind:checked=unpaid_only />" Unpaid only"</label>
        <span>{move || picked.count.get()}" selected"</span>
        <For each=move || shown.get() key=|o| o.id children=move |o| view! {
            <div>
                {o.customer}
                <Show when=move || !o.paid>
                    <button on:click=move |_| pay(o.id)>"Mark as paid"</button>
                </Show>
            </div>
        } />
    }
}
```

## 5. TypeScript — React + TanStack Query
```tsx
export function Orders({ initialOrders }: { initialOrders: Order[] }) {
  const [query, setQuery] = useState("");
  const [unpaidOnly, setUnpaidOnly] = useState(false);
  const [orders, setOrders] = useState(initialOrders);
  const shown = useMemo(
    () => orders.filter(o => (!unpaidOnly || !o.paid) && o.customer.includes(query)),
    [orders, unpaidOnly, query],
  );
  async function pay(id: number) {
    const prev = orders;
    setOrders(xs => xs.map(o => o.id === id ? { ...o, paid: true } : o));
    try { await fetch(`/orders/${id}/pay`, { method: "POST" }); } catch { setOrders(prev); }
  }
  return (
    <>
      <input value={query} onChange={e => setQuery(e.target.value)} />
      <label><input type="checkbox" checked={unpaidOnly} onChange={e => setUnpaidOnly(e.target.checked)} /> Unpaid only</label>
      {shown.map(o => (
        <div key={o.id}>
          {o.customer} — {o.paid ? "Paid" : "Open"}
          {!o.paid && <button onClick={() => pay(o.id)}>Mark as paid</button>}
        </div>
      ))}
    </>
  );
}
```
