<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import PipelineIcon from '$lib/modules/pipeline/ui/pipeline_icon.svelte';

	const { Story } = defineMeta({
		title: 'Components/Pipeline Icon',
		component: PipelineIcon,
		argTypes: { name: { control: 'text' } }
	});
</script>

{#snippet template(args: Record<string, any>)}
	<div class="p-8 text-neutral-900"><PipelineIcon name={args.name} class="size-10" /></div>
{/snippet}

<Story name="Chosen" args={{ name: 'headphones-20-filled' }} {template} />
<Story name="Default" args={{ name: undefined }} {template} />
<Story name="Unknown name" args={{ name: 'no-such-icon-20-filled' }} {template} />
