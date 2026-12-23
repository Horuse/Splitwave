<script lang="ts">
	import { Segmented } from '@splitwave/ui';
	import { useSvelteFlow, type Node, type NodeProps } from '@xyflow/svelte';
	import type { KeyInputNodeData, KeyInputSource } from '@splitwave/nodes';
	import Wrapper from '../node.svelte';
	import KeyCommand from '~icons/fluent/key-command-24-regular';
	import HotkeyBinder from './_hotkey_binder.svelte';
	import MidiBinder from './_midi_binder.svelte';
	import { useMidiLearn } from './_midi.svelte';
	import ControlSocket from '../_control_socket.svelte';
	import { CONTROL_OUT } from '../utils';
	import { getEnginePort } from '../../engine';

	type KeyInputNodeType = Node<KeyInputNodeData, 'keyInput'>;
	let { id, data }: NodeProps<KeyInputNodeType> = $props();

	const flow = useSvelteFlow();
	const engine = getEnginePort();

	const SOURCES: { label: string; value: KeyInputSource }[] = [
		{ label: 'Keyboard', value: 'keyboard' },
		{ label: 'MIDI', value: 'midi' }
	];

	let held = $derived(engine.control.isHigh(id, CONTROL_OUT));
	let learning = $state(false);
	let source = $derived(data.source ?? 'keyboard');
	let hotkey = $derived(source === 'keyboard' ? data.hotkey : undefined);

	useMidiLearn(
		() => learning,
		(midi) => set({ midi })
	);

	function set(patch: Partial<KeyInputNodeData>) {
		learning = false;
		flow.updateNodeData(id, patch);
	}
</script>

<Wrapper label="Key Input" icon={KeyCommand} accent="control">
	<div class="flex w-52 flex-col gap-2">
		<Segmented class="nodrag nopan" options={SOURCES} value={source} onSelect={(next) => set({ source: next })} />
		{#if source === 'keyboard'}
			<HotkeyBinder {hotkey} error={engine.control.hotkeyError(id)} onChange={(next) => set({ hotkey: next })} {held} />
		{:else}
			<MidiBinder binding={data.midi} {learning} onLearn={(next) => (learning = next)} onClear={() => set({ midi: undefined })} {held} />
		{/if}
		<!-- Output state, with the socket on the node edge. -->
		<div class="relative flex min-h-5 items-center justify-between text-[10px]">
			<span class="text-neutral-700">Output</span>
			<span class={['flex items-center gap-1.5 font-mono', held ? 'text-signal' : 'text-neutral-600']}>
				<span class={['size-1.5 rounded-full', held ? 'bg-signal' : 'bg-neutral-500']}></span>
				{held ? 'Pressed' : 'Released'}
			</span>
			<ControlSocket id={CONTROL_OUT} side="source" high={held} />
		</div>
	</div>
</Wrapper>
