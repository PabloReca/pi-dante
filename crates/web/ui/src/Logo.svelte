<script lang="ts">
  let { class: className = '' }: { class?: string } = $props()
</script>

<!-- Same drawing as public/icon.svg. -->
<svg class={className} viewBox="0 0 64 64" aria-hidden="true">
  <rect width="64" height="64" rx="15" fill="#c8102e" />
  <g fill="none" stroke="#fff" stroke-width="6.5" stroke-linecap="round" stroke-linejoin="round">
    <path d="M15 21H49" />
    <path d="M26.5 21.5C26.5 33 25 41.5 18.5 47" />
    <path d="M40 21.5V39Q40 46.5 47.5 46.5" />
  </g>
</svg>
