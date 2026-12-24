<script lang="ts">
	import { MeterBar, Segmented, Slider } from '@splitwave/ui';
	import { getContext, untrack } from 'svelte';
	import { useSvelteFlow, type Node, type NodeProps } from '@xyflow/svelte';
	import type { TimerMode, TimerNodeData } from '@splitwave/nodes';
	import Wrapper from '../node.svelte';
	import Hourglass from '~icons/fluent/hourglass-16-filled';
	import ControlPort from '../_control_port.svelte';
	import { CONTROL_OUT, PREVIEW_CTX, START_HANDLE } from '../utils';
	import { useControlInput } from '../state/control.svelte';
	import { getEnginePort } from '../../engine';

	type TimerNodeType = Node<TimerNodeData, 'timer'>;
	let { id, data }: NodeProps<TimerNodeType> = $props();

	const flow = useSvelteFlow();
	const engine = getEnginePort();
	const isPreview = getContext(PREVIEW_CTX) === true;
	const nodeId = untrack(() => id);
	const start = isPreview ? null : useControlInput(nodeId, START_HANDLE);

	const MODES: { label: string; value: TimerMode }[] = [
		{ label: 'Delay', value: 'delay' },
		{ label: 'Repeat', value: 'repeat' }
	];
	let high = $derived(engine.control.isHigh(nodeId, CONTROL_OUT));
	let running = $derived(start?.current ?? false);
	let progress = $state(0);

	// The engine keeps the time; the bar only animates between its signals. A
	// repeat starts over on every pulse.
	let pulses = $state(0);
	$effect(() => {
		if (high) untrack(() => pulses++);
	});
	$effect(() => {
		const { mode, ms } = data;
		pulses;
		progress = 0;
		if (!running) return;
		if (mode === 'delay' && untrack(() => high)) {
			progress = 1;
			return;
		}
		const since = performance.now();
		let frame = requestAnimationFrame(function tick(now) {
			progress = Math.min(Math.max(now - since, 0) / ms, 1);
			if (progress < 1) frame = requestAnimationFrame(tick);
		});
		return () => cancelAnimationFrame(frame);
	});

	function set(patch: Partial<TimerNodeData>) {
		flow.updateNodeData(nodeId, patch);
	}

	function formatTime(ms: number): string {
		return ms >= 1000 ? `${(ms / 1000).toFixed(ms % 1000 === 0 ? 0 : 2)} s` : `${ms} ms`;
	}
</script>

<Wrapper label="Timer" icon={Hourglass} accent="control">
	<div class="flex w-52 flex-col gap-3">
		<Segmented class="nodrag nopan" options={MODES} value={data.mode} onSelect={(mode) => set({ mode })} />
		<Slider
			class="nodrag nopan nowheel"
			label="Time"
			info="Delay mode: how long after start goes high the output turns on. Repeat mode: the pulse interval while start stays high."
			value={data.ms}
			min={50}
			max={10000}
			step={50}
			format={formatTime}
			defaultValue={1000}
			onChange={(ms) => set({ ms })} />
		<MeterBar class="h-1.5 rounded-full" trackClass="bg-(--field-bg,var(--lv-1))" pct={progress * 100} fillClass={high ? 'bg-signal' : 'bg-neutral-600'} />
		<div class="flex items-center justify-between">
			<ControlPort id={START_HANDLE} side="target" label="start" high={running} />
			<ControlPort id={CONTROL_OUT} side="source" label="out" {high} />
		</div>
	</div>
</Wrapper>
