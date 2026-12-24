import type { PluginDescriptor } from './types';

export type PluginKind = 'all' | 'effect' | 'instrument';

export const FORMAT_LABEL: Record<PluginDescriptor['format'], string> = { au: 'AU', clap: 'CLAP', vst3: 'VST3' };

/** Channel layouts say nothing about what a plugin is for. */
const LAYOUT_TAGS = new Set(['mono', 'stereo', 'surround', 'ambisonics', 'ambisonic', 'up-downmix', 'onlyrt']);

/** What the plugin says it is, in one spelling: CLAP writes `multi-effects`, VST3 `Reverb`. */
export function pluginTags(plugin: PluginDescriptor): string[] {
	const tags = plugin.tags
		// A CLAP vendor may add its own, spelled `vendor:tag`.
		.filter((tag) => !tag.includes(':') && !LAYOUT_TAGS.has(tag.toLowerCase()))
		.map((tag) => tag.replaceAll('-', ' '))
		.map((tag) => tag[0].toUpperCase() + tag.slice(1));
	return [...new Set(tags)];
}

export function searchPlugins(
	plugins: PluginDescriptor[],
	filter: { query: string; kind: PluginKind; format: PluginDescriptor['format'] | null }
): PluginDescriptor[] {
	const words = filter.query.toLowerCase().split(/\s+/).filter(Boolean);
	return plugins
		.filter((p) => filter.kind === 'all' || p.instrument === (filter.kind === 'instrument'))
		.filter((p) => !filter.format || p.format === filter.format)
		.filter((p) => {
			const text = [p.name, p.vendor, p.instrument ? 'instrument' : 'effect', FORMAT_LABEL[p.format], ...pluginTags(p), p.description]
				.join(' ')
				.toLowerCase();
			return words.every((word) => text.includes(word));
		})
		.sort((a, b) => a.name.localeCompare(b.name) || a.format.localeCompare(b.format));
}
