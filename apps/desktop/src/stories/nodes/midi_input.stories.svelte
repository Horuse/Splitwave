<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import NodeCanvas from '../harness/node_canvas.svelte';
	import { compose, dataArgs, envArgs } from '../harness/args';

	const { argTypes, args } = compose(
		dataArgs(
			{
				device: { control: 'select', options: [null, 'Keystation 49', 'Launchpad Mini'] },
				channel: { control: { type: 'number', min: 1, max: 16 } },
				mpe: { control: 'boolean' }
			},
			{ device: null, channel: null, mpe: false }
		),
		envArgs(['midiDevices'])
	);

	const { Story } = defineMeta({ title: 'Nodes/Inputs/MIDI Input', argTypes, args });
</script>

{#snippet template(a: Record<string, unknown>)}
	<NodeCanvas kind="midiInput" args={a} />
{/snippet}

<Story name="All devices" {template} />
<Story name="One device and channel" args={{ device: 'Keystation 49', channel: 10 }} {template} />
<Story name="MPE keyboard" args={{ mpe: true }} {template} />
<Story name="Device not connected" args={{ device: 'Old Keyboard' }} {template} />
<Story name="No devices" args={{ midiDevices: 0 }} {template} />
