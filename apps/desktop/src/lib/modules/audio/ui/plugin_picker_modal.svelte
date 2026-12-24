<script lang="ts">
	import { untrack } from 'svelte';
	import { Button, Chip, ScrollArea } from '@splitwave/ui';
	import type { PluginCatalog } from '@splitwave/nodes/engine';
	import { modalManager, type ModalBaseProps } from '$lib/modules/overlay/modal';
	import { FORMAT_LABEL, pluginTags, searchPlugins, type PluginKind } from '../plugin_search';
	import type { PluginDescriptor } from '../types';
	import Search from '~icons/fluent/search-16-filled';
	import Midi from '~icons/fluent/midi-16-filled';
	import Plug from '~icons/fluent/plug-connected-16-filled';
	import Refresh from '~icons/fluent/arrow-clockwise-16-filled';

	/** Resolves with the picked plugin's uid, `undefined` when dismissed. */
	let {
		modalId,
		catalog,
		current = null,
		initialQuery = '',
		initialKind = 'all'
	}: ModalBaseProps & { catalog: PluginCatalog; current?: string | null; initialQuery?: string; initialKind?: PluginKind } = $props();

	const KINDS: { value: PluginKind; label: string }[] = [
		{ value: 'all', label: 'All' },
		{ value: 'effect', label: 'Effects' },
		{ value: 'instrument', label: 'Instruments' }
	];

	let query = $state(untrack(() => initialQuery));
	let kind = $state<PluginKind>(untrack(() => initialKind));
	let format = $state<PluginDescriptor['format'] | null>(null);

	untrack(() => catalog.refresh());

	const formats = $derived([...new Set(catalog.plugins.map((p) => p.format))].sort());
	const matches = $derived(searchPlugins(catalog.plugins, { query, kind, format }));

	function pick(uid: string) {
		modalManager.close(modalId, uid);
	}
</script>

<div class="flex flex-col gap-3 px-5 pt-3 pb-5">
	<label class="flex items-center gap-2 rounded-lg border border-neutral-400 bg-neutral-200 px-3 transition-colors focus-within:border-neutral-600">
		<Search class="size-4 shrink-0 text-neutral-900" />
		<!-- svelte-ignore a11y_autofocus -->
		<input
			bind:value={query}
			autofocus
			placeholder="Search: name, vendor, reverb, synth"
			aria-label="Search plugins"
			onkeydown={(e) => {
				if (e.key === 'Enter' && matches.length) pick(matches[0].uid);
			}}
			class="min-w-0 flex-1 bg-transparent py-2 text-sm text-theme placeholder:text-neutral-900 focus:outline-none" />
		<span class="shrink-0 text-xs text-neutral-900 tabular-nums">{matches.length || ''}</span>
	</label>

	<div class="flex flex-wrap items-center gap-1.5">
		{#each KINDS as k (k.value)}
			<Chip selected={kind === k.value} onclick={() => (kind = k.value)}>{k.label}</Chip>
		{/each}
		{#if formats.length > 1}
			<span class="mx-1 h-4 w-px bg-neutral-400"></span>
			{#each formats as f (f)}
				<Chip selected={format === f} onclick={() => (format = format === f ? null : f)}>{FORMAT_LABEL[f]}</Chip>
			{/each}
		{/if}
		<Button class="ml-auto" size="xs" variant="ghost" disabled={catalog.scanning} onclick={() => catalog.rescan()}>
			<Refresh class={['size-3.5', catalog.scanning && 'animate-spin']} />
			Rescan
		</Button>
	</div>

	{#if catalog.error}
		<p role="alert" class="text-xs text-red-500">Plugin scan failed: {catalog.error}</p>
	{/if}

	<div class="overflow-hidden rounded-xl border border-neutral-300 bg-background">
		<ScrollArea class="h-[24rem]" viewportClass="h-full">
			{#if matches.length}
				<ul class="flex flex-col gap-0.5 p-2">
					{#each matches as p (p.uid)}
						{@const tags = pluginTags(p)}
						<li>
							<button
								type="button"
								aria-pressed={p.uid === current}
								title={p.path}
								onclick={() => pick(p.uid)}
								class={[
									'flex w-full cursor-pointer items-center gap-3 rounded-lg border px-2.5 py-2 text-left',
									p.uid === current ? 'border-brand/50 bg-brand/15' : 'border-transparent hover:bg-neutral-300'
								]}>
								<span
									class={[
										'flex size-9 shrink-0 items-center justify-center rounded-lg',
										p.instrument
											? 'bg-fuchsia-500/15 text-fuchsia-700 dark:text-fuchsia-300'
											: 'bg-violet-500/15 text-violet-700 dark:text-violet-300'
									]}>
									{#if p.instrument}<Midi class="size-4.5" />{:else}<Plug class="size-4.5" />{/if}
								</span>
								<span class="flex min-w-0 flex-1 flex-col gap-0.5">
									<span class="flex min-w-0 items-baseline gap-2">
										<span class="truncate text-sm font-medium text-theme">{p.name}</span>
										{#if p.vendor}<span class="shrink-0 text-xs text-neutral-900">{p.vendor}</span>{/if}
									</span>
									<span class="truncate text-xs text-neutral-900">
										{[p.instrument ? 'Instrument' : 'Effect', ...tags].join(', ')}{p.description ? `. ${p.description}` : ''}
									</span>
								</span>
								<span class="flex shrink-0 flex-col items-end gap-0.5">
									<span class="rounded-md bg-neutral-300 px-1.5 py-0.5 text-[10px] font-medium text-neutral-1000">
										{FORMAT_LABEL[p.format]}
									</span>
									{#if p.version}<span class="text-[10px] text-neutral-900 tabular-nums">{p.version}</span>{/if}
								</span>
							</button>
						</li>
					{/each}
				</ul>
			{:else}
				<p class="px-4 py-16 text-center text-xs text-neutral-900">
					{#if catalog.plugins.length}
						No plugins match. Try another word or filter.
					{:else if catalog.scanning}
						Scanning…
					{:else}
						No plugins installed. Install one and press Rescan.
					{/if}
				</p>
			{/if}
		</ScrollArea>
	</div>
</div>
