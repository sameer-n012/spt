<script lang="ts">
  // Three bars that move while the track plays. Its row also has the colors of the player.
  import { player } from "./player.svelte";
</script>

<span class={["mark", player.now?.isPlaying && "moves"]} role="img" aria-label="Playing">
  <span></span><span></span><span></span>
</span>

<style>
  .mark {
    display: inline-flex;
    align-items: flex-end;
    gap: 2px;
    height: 13px;
    margin-right: 8px;
  }
  .mark span {
    width: 4px;
    height: 100%;
    border-radius: 1px;
    background: currentcolor;
    transform: scaleY(0.45);
    transform-origin: bottom;
  }
  .mark span:nth-child(2) {
    transform: scaleY(1);
  }
  .moves span {
    animation: beat 900ms ease-in-out infinite alternate;
  }
  .moves span:nth-child(2) {
    animation-delay: -500ms;
  }
  .moves span:nth-child(3) {
    animation-delay: -1200ms;
  }
  @keyframes beat {
    from {
      transform: scaleY(0.25);
    }
    to {
      transform: scaleY(1);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .moves span {
      animation: none;
    }
  }
</style>
