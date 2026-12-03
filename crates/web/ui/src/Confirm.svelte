<script lang="ts" module>
  let resolve: ((ok: boolean) => void) | null = null
  let state = $state({ message: '', action: '' })
  let dialog: HTMLDialogElement | undefined

  /** The page's own confirmation, instead of the browser's. Resolves to true when accepted. */
  export function ask(message: string, action: string): Promise<boolean> {
    resolve?.(false)
    state.message = message
    state.action = action
    dialog?.showModal()
    return new Promise((r) => (resolve = r))
  }
</script>

<script lang="ts">
  import { t } from './i18n'

  function done(ok: boolean) {
    dialog?.close()
    resolve?.(ok)
    resolve = null
  }
</script>

<dialog bind:this={dialog} aria-label={state.action} onclose={() => done(false)}>
  <form class="grid gap-4" method="dialog" onsubmit={(e) => (e.preventDefault(), done(true))}>
    <p class="m-0">{state.message}</p>
    <div class="flex justify-end gap-2">
      <button class="btn" type="button" onclick={() => done(false)}>{t.cancel}</button>
      <button class="btn btn-primary">{state.action}</button>
    </div>
  </form>
</dialog>
