<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { Modal } from '@splitwave/ui';
	import type { PluginCatalog } from '@splitwave/nodes/engine';
	import PluginPickerModal from '$lib/modules/audio/ui/plugin_picker_modal.svelte';
	import { DEFAULT_ENV, mockPlugins } from '../harness/backend';

	const PLUGINS = mockPlugins({ ...DEFAULT_ENV, plugins: 6 });

	function catalog(count: number, scanning: boolean, error: string | null): PluginCatalog {
		const done = async () => {};
		return {
			plugins: PLUGINS.slice(0, count),
			scanning,
			scanned: !scanning,
			error,
			refresh: done,
			ensure: done,
			rescan: done,
			pick: async () => undefined
		};
	}

	const { Story } = defineMeta({
		title: 'Components/Plugin Picker',
		parameters: { layout: 'fullscreen' },
		argTypes: {
			count: { control: { type: 'range', min: 0, max: 6 } },
			scanning: { control: 'boolean' },
			error: { control: 'text' },
			current: { control: 'select', options: [null, ...PLUGINS.map((p) => p.uid)] },
			initialQuery: { control: 'text' },
			initialKind: { control: 'inline-radio', options: ['all', 'effect', 'instrument'] }
		},
		args: { count: 6, scanning: false, error: null, current: null, initialQuery: '', initialKind: 'all' }
	});
</script>

{#snippet template({ count, scanning, error, ...rest }: Record<string, any>)}
	<div class="h-[42rem]">
		<Modal title="Choose a plugin" size="lg" onClose={() => {}}>
			{#key JSON.stringify([count, scanning, error, rest])}
				<PluginPickerModal modalId="story" catalog={catalog(count, scanning, error)} {...rest as any} />
			{/key}
		</Modal>
	</div>
{/snippet}

<Story name="All plugins" {template} />
<Story name="Selected" args={{ current: 'plugin-4' }} {template} />
<Story name="Instruments" args={{ initialKind: 'instrument' }} {template} />
<Story name="Search" args={{ initialQuery: 'reverb' }} {template} />
<Story name="No match" args={{ initialQuery: 'zzzz' }} {template} />
<Story name="No plugins installed" args={{ count: 0 }} {template} />
<Story name="Scanning" args={{ count: 0, scanning: true }} {template} />
<Story name="Scan failed" args={{ error: 'the plugin folder cannot be read' }} {template} />
