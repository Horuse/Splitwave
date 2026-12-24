<script lang="ts">
	import { Position } from '@xyflow/svelte';
	import Handle from './_handle.svelte';
	import { midiEdgeStyle } from './utils';

	interface Props {
		id: string;
		side: 'source' | 'target';
	}
	let { id, side }: Props = $props();
</script>

<div class={['relative flex min-h-4 items-center font-mono text-[9px] text-neutral-900', side === 'source' && 'justify-end']}>
	midi
	<Handle type={side} {id} position={side === 'source' ? Position.Right : Position.Left} class="handle" style={midiEdgeStyle(side)} />
</div>
