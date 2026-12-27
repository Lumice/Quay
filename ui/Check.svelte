<script>
  import { Check, Minus } from "@lucide/svelte";
  export let checked = false,
    mixed = false,
    label,
    disabled = false;
</script>

<button
  class="check"
  class:marked={checked || mixed}
  role="checkbox"
  aria-label={label}
  aria-checked={mixed ? "mixed" : checked}
  {disabled}
  on:click
>
  {#if mixed}<Minus />{:else if checked}<Check />{/if}
</button>
