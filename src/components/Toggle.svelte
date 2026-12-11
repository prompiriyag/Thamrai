<script lang="ts">
  let {
    checked,
    label,
    disabled = false,
    onchange,
  }: { checked: boolean; label: string; disabled?: boolean; onchange: (v: boolean) => void } = $props();
</script>

<button class="toggle" class:on={checked} role="switch" aria-checked={checked} aria-label={label} {disabled} onclick={() => onchange(!checked)}>
  <span class="knob"></span>
</button>

<style>
  .toggle {
    all: unset;
    box-sizing: border-box;
    width: 46px;
    height: 24px;
    background: #3a3a40;
    border: 1px solid #55555d;
    position: relative;
    cursor: pointer;
    flex: none;
  }
  .toggle.on {
    background: var(--accent);
    border-color: var(--accent);
  }
  .toggle:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .toggle:focus-visible {
    outline: 2px solid var(--white);
    outline-offset: 3px;
  }
  .knob {
    position: absolute;
    top: 2px;
    left: 2px;
    width: 18px;
    height: 18px;
    background: #c8c8ce;
  }
  .on .knob {
    transform: translateX(22px);
    background: #fff;
  }
</style>
