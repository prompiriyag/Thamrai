<script lang="ts">
  import { HEAT_COLORS } from "../lib/theme";
</script>

<div class="scale" aria-hidden="true">
  <span>Less</span>
  {#each HEAT_COLORS as c, i (i)}<i class:empty={i === 0} style:background={c}></i>{/each}
  <span>More</span>
</div>

<style>
  .scale {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 4px;
    margin-top: 12px;
    font-size: 12px;
    color: var(--faint);
  }
  i {
    width: 12px;
    height: 12px;
    display: inline-block;
  }
  i.empty {
    box-shadow: inset 0 0 0 1px var(--line);
  }
  span:first-child {
    margin-right: 4px;
  }
  span:last-child {
    margin-left: 4px;
  }
</style>
