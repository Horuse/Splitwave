<script lang="ts">
	import { Combobox, Toggle, Tooltip } from '@splitwave/ui';
	import { useSvelteFlow, type Node, type NodeProps } from '@xyflow/svelte';
	import { onMount } from 'svelte';
	import type { MidiInputNodeData } from '@splitwave/nodes';
	import Wrapper from '../node.svelte';
	import Midi from '~icons/fluent/midi-16-filled';
	import MidiPort from '../_midi_port.svelte';
	import { MIDI_OUT } from '../utils';
	import { getEnginePort } from '../../engine';

	type MidiInputNodeType = Node<MidiInputNodeData, 'midiInput'>;
	let { id, data }: NodeProps<MidiInputNodeType> = $props();

	const flow = useSvelteFlow();
	const engine = getEnginePort();

	const CHANNELS = Array.from({ length: 16 }, (_, i) => ({ value: String(i + 1), label: `Channel ${i + 1}` }));

	let missing = $derived(!!data.device && !engine.midiDevices.includes(data.device));
	// An unplugged device stays chosen: it plays again once it is back.
	let devices = $derived([
		...(missing && data.device ? [{ value: data.device, label: data.device, subtitle: 'Not connected' }] : []),
		...engine.midiDevices.map((name) => ({ value: name, label: name }))
	]);

	function set(patch: Partial<MidiInputNodeData>) {
		flow.updateNodeData(id, patch);
	}

	onMount(() => void engine.refreshMidiDevices());
</script>

<Wrapper label="MIDI Input" icon={Midi} accent="input">
	<div class="flex w-50 flex-col gap-2">
		<Combobox
			class="nodrag nopan w-full"
			options={devices}
			value={data.device ?? null}
			placeholder="All devices"
			emptyHint="No MIDI devices connected"
			onOpen={() => engine.refreshMidiDevices()}
			onChange={(device) => set({ device })} />
		{#if missing}
			<p class="text-xs text-amber-600">Not connected</p>
		{/if}
		{#if !data.mpe}
			<Combobox
				class="nodrag nopan w-full"
				options={CHANNELS}
				value={data.channel ? String(data.channel) : null}
				placeholder="All channels"
				onChange={(channel) => set({ channel: channel === null ? null : Number(channel) })} />
		{/if}
		<Tooltip
			text="For a keyboard that bends, presses and slides each key on its own. Switch MPE on in the keyboard too. It uses every channel, so there is none to pick.">
			<Toggle class="nodrag nopan" size="sm" label="MPE keyboard" checked={data.mpe ?? false} onChange={(mpe) => set({ mpe })} />
		</Tooltip>
		<MidiPort id={MIDI_OUT} side="source" />
	</div>
</Wrapper>
