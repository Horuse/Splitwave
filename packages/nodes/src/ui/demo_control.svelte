<script lang="ts">
	import { onDestroy, untrack } from 'svelte';
	import { useEdges, useNodes, useSvelteFlow } from '@xyflow/svelte';
	import type { DemoPort } from '../engine';
	import { ControlSim, type SimCable, type SimOutput } from '../engine/control_sim';
	import { parsePort } from './utils';

	/** Runs the control nodes of a canvas that has no engine. Goes inside its SvelteFlow. */
	let { port }: { port: DemoPort } = $props();

	const flow = useSvelteFlow();
	const nodes = useNodes();
	const edges = useEdges();
	const sim = new ControlSim();
	const { control, listen } = untrack(() => port);

	let timer: ReturnType<typeof setTimeout> | undefined;

	function deliver(out: SimOutput) {
		control.set(out.signals);
		for (const a of out.actions) if (a.kind === 'state') flow.updateNodeData(a.node, a.patch);
		clearTimeout(timer);
		const due = sim.deadline();
		if (due !== null) timer = setTimeout(() => deliver(sim.advance(performance.now())), Math.max(0, due - performance.now()));
	}

	$effect(() => {
		const specs = nodes.current.map((n) => ({ id: n.id, kind: n.type ?? '', data: n.data }));
		const cables = edges.current.flatMap((e): SimCable[] => {
			const from = parsePort(e.sourceHandle);
			const to = parsePort(e.targetHandle);
			return from?.signal === 'control' && to?.signal === 'control' ? [[e.source, from.name, e.target, to.name]] : [];
		});
		untrack(() => deliver(sim.apply(specs, cables, performance.now())));
	});

	const unlisten = listen<{ nodeId: string; peaks: number[] }>('audio://meter', (p) =>
		deliver(sim.handle({ kind: 'level', node: p.nodeId, peak: Math.max(0, ...p.peaks) }, performance.now()))
	);

	onDestroy(() => {
		unlisten();
		clearTimeout(timer);
	});
</script>
