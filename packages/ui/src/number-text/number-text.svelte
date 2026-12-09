<script lang="ts">
	import type { ClassValue } from 'svelte/elements';

	interface Props {
		value: number;
		prefix?: string;
		suffix?: string;
		/** Intl.NumberFormat options: fraction digits, compact notation. */
		format?: Intl.NumberFormatOptions;
		class?: ClassValue;
	}

	let { value, prefix = '', suffix = '', format = { maximumFractionDigits: 0 }, class: className }: Props = $props();

	let text = $derived(prefix + new Intl.NumberFormat('en-US', format).format(value) + suffix);
</script>

<span class={['tabular-nums', className]}>{text}</span>
