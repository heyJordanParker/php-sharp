<script>
  let { title, open, onToggle, children } = $props()
</script>

<section class="mt-6 rounded-md border p-3">
  <button id="note" aria-expanded={open} onclick={() => onToggle()}>{title}</button>
  {#if open}{@render children()}{/if}
</section>
