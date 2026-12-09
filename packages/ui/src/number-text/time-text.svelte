<script lang="ts">
	import type { ClassValue } from 'svelte/elements';

	interface Props {
		/** Duration in milliseconds. */
		value: number;
		/** Show milliseconds after seconds. */
		milliseconds?: boolean;
		class?: ClassValue;
	}

	let { value, milliseconds = false, class: className }: Props = $props();

	const SECOND = 1000;
	const MINUTE = 60 * SECOND;
	const HOUR = 60 * MINUTE;
	const DAY = 24 * HOUR;

	let parts = $derived({
		days: Math.floor(value / DAY),
		hours: Math.floor((value % DAY) / HOUR),
		minutes: Math.floor((value % HOUR) / MINUTE),
		seconds: Math.floor((value % MINUTE) / SECOND),
		ms: Math.floor(value % SECOND)
	});

	let text = $derived(
		[
			parts.days > 0 && `${parts.days}d`,
			(parts.days > 0 || parts.hours > 0) && `${parts.hours}h`,
			(parts.days > 0 || parts.hours > 0 || parts.minutes > 0) && `${parts.minutes}m`,
			`${parts.seconds}s`,
			milliseconds && `${parts.ms}ms`
		]
			.filter(Boolean)
			.join(' ')
	);
</script>

<!-- Larger units appear only once reached, so a short run reads "12s", not "0d 0h 0m 12s". -->
<span class={['tabular-nums', className]}>{text}</span>
