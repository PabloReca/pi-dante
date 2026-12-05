<script lang="ts">
  import type { Audio } from './api'
  import Monitor from './Monitor.svelte'
  import Oscillator from './Oscillator.svelte'

  let { audio, loggedIn, onerror }: { audio: Audio; loggedIn: boolean; onerror: (message: string) => void } = $props()
</script>

<div class="grid items-stretch gap-4 md:grid-cols-2">
  <Oscillator {audio} enabled={loggedIn} {onerror} />
  <Monitor {audio} {loggedIn} />
</div>
