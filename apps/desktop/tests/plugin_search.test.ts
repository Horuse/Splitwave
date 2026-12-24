import { describe, expect, test } from 'bun:test';
import { pluginTags, searchPlugins } from '../src/lib/modules/audio/plugin_search';
import type { PluginDescriptor } from '../src/lib/modules/audio/types';

function plugin(patch: Partial<PluginDescriptor>): PluginDescriptor {
	return {
		uid: patch.name ?? '',
		format: 'clap',
		path: '',
		pluginId: '',
		name: '',
		vendor: '',
		version: '',
		instrument: false,
		tags: [],
		description: '',
		...patch
	};
}

const ALL = [
	plugin({ name: 'Verb', vendor: 'Acme', tags: ['reverb', 'stereo'] }),
	plugin({ name: 'Keys', vendor: 'Acme', instrument: true, tags: ['synthesizer'] }),
	plugin({ name: 'Duck', vendor: 'Other', format: 'vst3', tags: ['Dynamics'] })
];
const names = (filter: Partial<Parameters<typeof searchPlugins>[1]>) =>
	searchPlugins(ALL, { query: '', kind: 'all', format: null, ...filter }).map((p) => p.name);

describe('plugin search', () => {
	test('lists everything by name', () => expect(names({})).toEqual(['Duck', 'Keys', 'Verb']));
	test('splits effects from instruments', () => {
		expect(names({ kind: 'effect' })).toEqual(['Duck', 'Verb']);
		expect(names({ kind: 'instrument' })).toEqual(['Keys']);
	});
	test('narrows to one format', () => expect(names({ format: 'vst3' })).toEqual(['Duck']));
	test('needs every word, in any field', () => {
		expect(names({ query: 'acme reverb' })).toEqual(['Verb']);
		expect(names({ query: 'acme dynamics' })).toEqual([]);
	});
	test('leaves layouts and vendor tags out', () => expect(pluginTags(plugin({ tags: ['multi-effects', 'Stereo', 'acme:odd'] }))).toEqual(['Multi effects']));
});
