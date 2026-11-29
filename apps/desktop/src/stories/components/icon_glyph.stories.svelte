<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import IconGlyph from '$lib/modules/pipeline/ui/icon_glyph.svelte';

	const HEADPHONES = {
		viewBox: '0 0 20 20',
		body: '<path fill="currentColor" d="M3 10a7 7 0 0 1 14 0v1h-3.5a.5.5 0 0 0-.5.5v6a.5.5 0 0 0 .5.5H16a2 2 0 0 0 2-2v-6a8 8 0 1 0-16 0v6a2 2 0 0 0 2 2h2.5a.5.5 0 0 0 .5-.5v-6a.5.5 0 0 0-.5-.5H3z"/>'
	};

	const { Story } = defineMeta({ title: 'Components/Icon Glyph', component: IconGlyph, args: { svg: HEADPHONES } });
</script>

{#snippet template(args: Record<string, any>)}
	<div class="flex items-center gap-4 p-8 text-neutral-900">
		<IconGlyph svg={args.svg} class="size-5" />
		<IconGlyph svg={args.svg} class="size-10 text-brand" />
	</div>
{/snippet}

<Story name="Sizes and colour" {template} />
