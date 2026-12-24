export type DeviceKind = 'input' | 'output';

export interface AudioDevice {
	id: string;
	name: string;
	kind: DeviceKind;
}

export interface AudioApplication {
	bundleId: string;
	name: string;
	/** Base64-encoded PNG icon (data URL body, no scheme prefix). */
	icon?: string | null;
}

export interface PluginDescriptor {
	uid: string;
	format: 'clap' | 'au' | 'vst3';
	path: string;
	pluginId: string;
	name: string;
	vendor: string;
	version: string;
	/** Plays the notes it is sent, rather than processing audio. */
	instrument: boolean;
	/** What the plugin says it is, in its own words. */
	tags: string[];
	/** The plugin's own one-line description; empty when it has none. */
	description: string;
}

export interface PluginStatus {
	/** Reference of the plugin actually running, null while none is loaded. */
	path: string | null;
	hasEditor: boolean;
	/** Copies of the plugin the node runs, one per group of channels; 0 while none runs. */
	copies: number;
}

export interface PluginParam {
	id: number;
	name: string;
	min: number;
	max: number;
	default: number;
	value: number;
	step: number;
	readOnly: boolean;
}

export interface NativeDeviceInfo {
	sampleRate: number;
	channels: number;
	sampleFormat: string;
}

/** `db` is the device's own attenuation; `null` when the backend can't report it. */
export interface DeviceVolume {
	scalar: number;
	db: number | null;
}

export type PermissionState = 'allowed' | 'denied' | 'unknown';

/** `systemaudio` has no preflight API — it resolves on the first capture. */
export type PermissionKind = 'systemaudio' | 'screenrecording' | 'none';

export interface CapturePermission {
	kind: PermissionKind;
	state: PermissionState;
}
