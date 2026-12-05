<script lang="ts">
  import { ApiError, control, getState, login, logout, type State } from './api'
    import { t } from './i18n'
  import Settings from './Settings.svelte'
  import Tools from './Tools.svelte'
  import Meters from './Meters.svelte'
  import Observability from './Observability.svelte'
  import Confirm from './Confirm.svelte'
  import Logo from './Logo.svelte'

  let data = $state<State | null>(null)
  const TABS = ['settings', 'meters', 'tools', 'observability'] as const
  type Tab = (typeof TABS)[number]
  const tabOf = (): Tab => TABS.find((x) => location.hash === `#${x}`) ?? 'settings'
  const tabName = (x: Tab) => ({ settings: t.tabSettings, meters: t.tabMeters, observability: t.tabObservability, tools: t.tabTools })[x]
  let tab = $state<Tab>(tabOf())
  $effect(() => {
    const follow = () => (tab = tabOf())
    addEventListener('hashchange', follow)
    return () => removeEventListener('hashchange', follow)
  })
  let offline = $state(false)
  let message = $state('')
  let busy = $state(false)
  let password = $state('')
  let loginError = $state('')
  let dialog: HTMLDialogElement

  let canEdit = $derived(!!data?.auth.logged_in && !busy)
  let audio = $derived(data?.audio ?? null)
  let sys = $derived(data?.system ?? null)
  let clock = $derived(data?.clock ?? null)
  // The audio keeps its last clock, so it alone cannot tell that the leader is gone.
  let locked = $derived(!!audio?.clock_ready && ['Slave', 'Master'].includes(clock?.port_state ?? ''))

  async function refresh() {
    try {
      data = await getState()
      offline = false
    } catch {
      offline = true
    }
  }

  $effect(() => {
    let stopped = false
    const loop = async () => {
      while (!stopped) {
        await refresh()
        await new Promise((r) => setTimeout(r, document.hidden ? 5000 : 300))
      }
    }
    loop()
    return () => (stopped = true)
  })

  async function send(body: object) {
    busy = true
    message = ''
    try {
      await control(body)
    } catch (e) {
      message = (e as Error).message
    }
    busy = false
    await refresh()
  }

  async function submit(e: Event) {
    e.preventDefault()
    loginError = ''
    try {
      await login(password)
      dialog.close()
      await refresh()
    } catch (e) {
      const status = e instanceof ApiError ? e.status : 0
      loginError = status === 401 ? t.wrongPassword : status === 429 ? t.tooMany : (e as Error).message
    }
    password = ''
  }

  async function leave() {
    await logout().catch(() => {})
    await refresh()
  }

  let alerts = $derived.by(() => {
    const x = sys?.throttled
    if (!x) return []
    const out = [x.undervoltage && t.undervoltage, x.hot && t.hot, (x.throttled || x.frequency_capped) && t.slowed].filter(Boolean)
    return out.length || !x.since_boot ? out : [t.past]
  })
</script>

<div class="mx-auto max-w-6xl p-4">
  <header class="mb-4 flex items-center gap-3">
    <Logo class="size-9 shrink-0" />
    <h1 class="m-0 text-2xl font-bold [overflow-wrap:anywhere]">{audio?.name ?? 'pi-dante'}</h1>
    {#if audio}
      <span class="rounded-full border px-2.5 py-0.5 text-sm {locked ? 'text-ok' : 'text-bad'}">{locked ? t.locked : t.noClock}</span>
    {/if}
    <span class="grow"></span>
    {#if data?.auth.logged_in}
      <button class="btn" onclick={leave}>{t.logout}</button>
    {:else if data?.auth.password_set}
      <button class="btn btn-primary" onclick={() => dialog.showModal()}>{t.login}</button>
    {/if}
  </header>

  {#if offline}<p class="notice border-l-bad" role="alert">{t.offline}</p>{/if}
  {#if message}<p class="notice border-l-bad" role="alert">{message}</p>{/if}
  {#each alerts as a}<p class="notice border-l-warn" role="alert">{a}</p>{/each}
  {#if data && !data.auth.password_set}
    <p class="notice">{t.noPassword}</p>
  {:else if data && !data.auth.logged_in}
    <p class="notice">{t.loginHint}</p>
  {/if}

  {#if data}
    <div class="mb-4 flex flex-wrap border-b border-line sm:gap-1" role="tablist">
      {#each TABS as x}
        <a
          role="tab"
          href="#{x}"
          aria-selected={tab === x}
          class="-mb-px shrink-0 border-b-2 px-2.5 py-2 whitespace-nowrap no-underline sm:px-4 {tab === x ? 'border-accent text-ink' : 'border-transparent text-muted hover:text-ink'}"
        >{tabName(x)}</a>
      {/each}
    </div>

    <div hidden={tab !== 'observability'}><Observability {data} /></div>
    {#if !audio}
      <p class="notice border-l-bad" hidden={tab === 'observability'}>{t.audioDown}</p>
    {:else}
      <div hidden={tab !== 'meters'}><Meters {audio} visible={tab === 'meters'} /></div>
      <main class="grid gap-4" hidden={tab !== 'settings'}>
        <Settings {audio} {canEdit} {send} />
      </main>
      <div hidden={tab !== 'tools'}><Tools {audio} loggedIn={data.auth.logged_in} onerror={(m) => (message = m)} /></div>
    {/if}
    <footer class="my-5 text-center text-sm text-muted">pi-dante {data.version} · {t.unofficial}</footer>
  {/if}
</div>

<Confirm />

<dialog bind:this={dialog} aria-label={t.login}>
  <form class="grid gap-4" onsubmit={submit}>
    <label class="grid gap-1">{t.password}<input class="field" type="password" autocomplete="current-password" bind:value={password} required /></label>
    {#if loginError}<p class="notice m-0 border-l-bad" role="alert">{loginError}</p>{/if}
    <div class="flex justify-end gap-2">
      <button class="btn" type="button" onclick={() => dialog.close()}>{t.cancel}</button>
      <button class="btn btn-primary">{t.login}</button>
    </div>
  </form>
</dialog>
