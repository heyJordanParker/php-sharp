<script>
  import { Collapsible } from "bits-ui";
  let { title, open, onOpenChange, children } = $props();
</script>
<Collapsible.Root {open} {onOpenChange}>
  <Collapsible.Trigger>{title}</Collapsible.Trigger>
  <Collapsible.Content>{@render children()}</Collapsible.Content>
</Collapsible.Root>
