import type { ControlSnapshot } from '@splitwave/nodes/generated/ControlSnapshot';
import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { appSettings } from '$lib/modules/settings/stores.svelte';
import type { LatencyReport } from '@splitwave/nodes/generated/LatencyReport';
import type { PluginFormat } from '@splitwave/nodes/generated/PluginFormat';
import type { PortLayout } from '@splitwave/nodes/generated/PortLayout';

/** Rate and buffer every device stream opens with. */
function engineFormat() {
	return { sampleRate: appSettings.pipelineSampleRate, bufferFrames: appSettings.bufferFrames };
}
import type {
	AudioApplication,
	AudioDevice,
	AudioStateEvent,
	CapturePermission,
	DeviceVolume,
	NativeDeviceInfo,
	PluginDescriptor,
	PluginParam,
	PluginStatus,
	StartPipelinePayload,
	VirtualDeviceConfig,
	VirtualDriverStatus,
	WindowsVirtualCableStatus,
	VolumeChange
} from './types';

const AUDIO_STATE_EVENT = 'audio://state';
const DEVICE_VOLUME_EVENT = 'audio://device_volume';

export const methods = {
	scanPlugins: (full: boolean): Promise<PluginDescriptor[]> => invoke<PluginDescriptor[]>('scan_plugins', { full }),
	openPluginEditor: (nodeId: string, title: string): Promise<void> => invoke('open_plugin_editor', { nodeId, title }),
	closePluginEditor: (nodeId: string): Promise<void> => invoke('close_plugin_editor', { nodeId }),
	getPluginState: (nodeId: string): Promise<string | null> => invoke<string | null>('get_plugin_state', { nodeId }),
	getPluginParams: (nodeId: string): Promise<PluginParam[]> => invoke<PluginParam[]>('get_plugin_params', { nodeId }),
	pluginStatus: (nodeId: string): Promise<PluginStatus> => invoke<PluginStatus>('plugin_status', { nodeId }),
	probePluginPorts: (format: PluginFormat, path: string, pluginId: string): Promise<PortLayout> =>
		invoke<PortLayout>('probe_plugin_ports', { format, path, pluginId }),
	onPluginEditorClosed: (cb: (nodeId: string) => void): Promise<UnlistenFn> =>
		listen<string>('plugin://editor-closed', (e) => cb(e.payload)).then((un) => un),
	listInputDevices: (): Promise<AudioDevice[]> => invoke<AudioDevice[]>('list_input_devices'),
	listOutputDevices: (): Promise<AudioDevice[]> => invoke<AudioDevice[]>('list_output_devices'),
	listMidiDevices: (): Promise<string[]> => invoke<string[]>('list_midi_devices'),
	playCue: (deviceId: string, muted: boolean, gain: number, beep = false): Promise<void> => invoke('play_cue', { deviceId, muted, gain, beep }),
	listAudioApplications: (): Promise<AudioApplication[]> => invoke<AudioApplication[]>('list_audio_applications'),
	getAppIcons: (bundleIds: string[]): Promise<Record<string, string>> => invoke<Record<string, string>>('get_app_icons', { bundleIds }),
	deviceInfo: (kind: 'input' | 'output', name: string): Promise<NativeDeviceInfo> => invoke<NativeDeviceInfo>('device_info', { kind, name }),
	captureDeviceInfo: (kind: 'system' | 'app', pipelineSampleRate?: number): Promise<NativeDeviceInfo> =>
		invoke<NativeDeviceInfo>('capture_device_info', { kind, pipelineSampleRate }),
	checkCapturePermission: (): Promise<CapturePermission> => invoke<CapturePermission>('check_capture_permission'),
	pathExists: (path: string): Promise<boolean> => invoke<boolean>('path_exists', { path }),
	/** Min/max peak bins read from a WAV/AIFF file for a requested frame range. */
	readFilePeaks: (
		path: string,
		startFrame: number,
		framesPerBin: number,
		binCount: number
	): Promise<{
		sampleRate: number;
		channels: number;
		totalFrames: number;
		startFrame: number;
		mins: number[][];
		maxs: number[][];
	}> => invoke('read_file_peaks', { path, startFrame, framesPerBin, binCount }),
	isPipelineRunning: (): Promise<boolean> => invoke<boolean>('is_pipeline_running'),
	getLatencyReport: (): Promise<LatencyReport> => invoke<LatencyReport>('latency_report'),
	startPipeline: (graph: StartPipelinePayload): Promise<void> => invoke('start_pipeline', { graph: { ...engineFormat(), ...graph } }),
	stopPipeline: (): Promise<void> => invoke('stop_pipeline'),
	/** Hot-reconfigure a running pipeline. Errors with `NotRunning` if no
	 *  pipeline is active — callers should fall back to `startPipeline`. */
	reconcilePipeline: (graph: StartPipelinePayload): Promise<void> => invoke('reconcile_pipeline', { graph: { ...engineFormat(), ...graph } }),
	setKeysTakenOver: (on: boolean): Promise<void> => invoke('set_keys_taken_over', { on }),
	controlSnapshot: (): Promise<ControlSnapshot> => invoke('control_snapshot'),
	/** No-op when the pipeline isn't running; callers can fire-and-forget. */
	updateEffect: (nodeId: string, data: Record<string, unknown>): Promise<void> => invoke('update_effect', { nodeId, data }),
	/** Seek an AudioFile input. No-op when not running. */
	seekAudioFile: (nodeId: string, frame: number): Promise<void> => invoke('seek_audio_file', { nodeId, frame }),
	/** Live loop toggle for an AudioFile input. No-op when not running. */
	setAudioFileLoop: (nodeId: string, enabled: boolean): Promise<void> => invoke('set_audio_file_loop', { nodeId, enabled }),
	/** Pause or resume an AudioFile input. No-op when not running. */
	setAudioFilePaused: (nodeId: string, paused: boolean): Promise<void> => invoke('set_audio_file_paused', { nodeId, paused }),
	/** Live volume update for an input node (App Audio, System Audio, Audio File). No-op when not running. */
	setInputVolume: (nodeId: string, scalar: number): Promise<void> => invoke('set_input_volume', { nodeId, scalar }),
	/** `null` when the device has no software-settable volume in that scope. */
	getDeviceVolume: (kind: 'input' | 'output', name: string): Promise<DeviceVolume | null> => invoke<DeviceVolume | null>('get_device_volume', { kind, name }),
	/** Starts `audio://device_volume` for this device. Throws when the OS reports no changes for it. */
	watchDeviceVolume: (kind: 'input' | 'output', name: string): Promise<void> => invoke('watch_device_volume', { kind, name }),
	unwatchDeviceVolume: (kind: 'input' | 'output', name: string): Promise<void> => invoke('unwatch_device_volume', { kind, name }),
	onDeviceVolume: (cb: (e: VolumeChange) => void): Promise<UnlistenFn> => listen<VolumeChange>(DEVICE_VOLUME_EVENT, (evt) => cb(evt.payload)),
	/** Throws when not settable. */
	setDeviceVolume: (kind: 'input' | 'output', name: string, scalar: number): Promise<void> => invoke('set_device_volume', { kind, name, scalar }),
	onState: (cb: (e: AudioStateEvent) => void): Promise<UnlistenFn> => listen<AudioStateEvent>(AUDIO_STATE_EVENT, (evt) => cb(evt.payload)),
	onInputError: (cb: (e: { nodeId: string; error: string }) => void): Promise<UnlistenFn> =>
		listen<{ nodeId: string; error: string }>('audio://input_error', (evt) => cb(evt.payload)),
	onSpeakerError: (cb: (e: { nodeId: string; error?: string }) => void): Promise<UnlistenFn> =>
		listen<{ nodeId: string; error?: string }>('audio://speaker_error', (evt) => cb(evt.payload)),
	virtualDriverStatus: (): Promise<VirtualDriverStatus> => invoke<VirtualDriverStatus>('virtual_driver_status'),
	windowsVirtualCableStatus: (): Promise<WindowsVirtualCableStatus> => invoke<WindowsVirtualCableStatus>('windows_virtual_cable_status'),
	installWindowsVirtualCable: (): Promise<WindowsVirtualCableStatus> => invoke<WindowsVirtualCableStatus>('install_windows_virtual_cable'),
	installVirtualDriver: (): Promise<void> => invoke('install_virtual_driver'),
	uninstallVirtualDriver: (): Promise<void> => invoke('uninstall_virtual_driver'),
	applyVirtualDevices: (devices: VirtualDeviceConfig[]): Promise<void> => invoke('apply_virtual_devices', { devices }),
	webrtcCreateOffer: (nodeId: string, opusBitrate: number, opusApplication: string): Promise<{ peerId: string; offerCode: string }> =>
		invoke('webrtc_create_offer', { nodeId, opusBitrate, opusApplication }),
	webrtcAcceptOffer: (nodeId: string, offerCode: string, opusBitrate: number, opusApplication: string): Promise<{ peerId: string; answerCode: string }> =>
		invoke('webrtc_accept_offer', { nodeId, offerCode, opusBitrate, opusApplication }),
	webrtcCompleteHandshake: (nodeId: string, answerCode: string): Promise<void> => invoke('webrtc_complete_handshake', { nodeId, answerCode }),
	webrtcDisconnectPeer: (nodeId: string, peerId: string): Promise<void> => invoke('webrtc_disconnect_peer', { nodeId, peerId }),
	webrtcSetPeerMuted: (nodeId: string, peerId: string, muted: boolean): Promise<void> => invoke('webrtc_set_peer_muted', { nodeId, peerId, muted }),
	/** Sets the local participant name and input count, shared over the ctrl channel. */
	webrtcSetIdentity: (nodeId: string, name: string, channels: number, codec: string, opusBitrate: number, opusApplication: string): Promise<void> =>
		invoke('webrtc_set_identity', {
			nodeId,
			name,
			channels,
			codec,
			opusBitrate,
			opusApplication
		}),
	onWebrtcConnected: (cb: (e: { nodeId: string; peerId: string }) => void): Promise<UnlistenFn> =>
		listen<{ nodeId: string; peerId: string }>('audio://webrtc_connected', (evt) => cb(evt.payload)),
	onWebrtcDisconnected: (cb: (e: { nodeId: string; peerId: string }) => void): Promise<UnlistenFn> =>
		listen<{ nodeId: string; peerId: string }>('audio://webrtc_disconnected', (evt) => cb(evt.payload)),
	onWebrtcError: (cb: (e: { nodeId: string; error: string }) => void): Promise<UnlistenFn> =>
		listen<{ nodeId: string; error: string }>('audio://webrtc_error', (evt) => cb(evt.payload)),
	/** A peer shared its participant name and input count over the ctrl channel. */
	onWebrtcMeta: (cb: (e: { nodeId: string; peerId: string; name: string; channels: number }) => void): Promise<UnlistenFn> =>
		listen<{ nodeId: string; peerId: string; name: string; channels: number }>('audio://webrtc_meta', (evt) => cb(evt.payload)),
	/** SHA-256 hex of a room password; empty string when no password is set. */
	webrtcHashPassword: async (password: string): Promise<string> => {
		if (!password) return '';
		const digest = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(password));
		return [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, '0')).join('');
	},
	/** Host: creates a room and returns the 6-char room code. Connection completes via onWebrtcConnected. */
	webrtcCreateRoom: (nodeId: string, opusBitrate: number, opusApplication: string, passwordHash: string): Promise<string> =>
		invoke<string>('webrtc_create_room', { nodeId, opusBitrate, opusApplication, passwordHash }),
	/** Guest: joins a room by code. Connection completes via onWebrtcConnected. */
	webrtcJoinRoom: (nodeId: string, roomCode: string, opusBitrate: number, opusApplication: string, passwordHash: string): Promise<void> =>
		invoke('webrtc_join_room', { nodeId, roomCode, opusBitrate, opusApplication, passwordHash }),
	/** Cancels hosting/joining: aborts signaling, drops peers, resets the room. */
	webrtcLeaveRoom: (nodeId: string): Promise<void> => invoke('webrtc_leave_room', { nodeId }),
	/** Returns RTT ping in ms per display peer ID. 0 = no ping yet. */
	webrtcPeerPings: (nodeId: string): Promise<Record<string, number>> => invoke<Record<string, number>>('webrtc_peer_pings', { nodeId }),
	/** Per-peer RTT ping (ms) and cumulative received/lost packet counters. */
	webrtcPeerStats: (nodeId: string): Promise<Record<string, { pingMs: number; packets: number; lost: number }>> => invoke('webrtc_peer_stats', { nodeId }),
	/** Jitter buffer depth in ms: the latency the receive path itself adds. */
	webrtcBufferMs: (nodeId: string): Promise<number> => invoke('webrtc_buffer_ms', { nodeId }),
	/** Binds the receive port so an unrouted node can still report its stream. */
	netReceiverListen: (nodeId: string, port: number): Promise<void> => invoke('net_receiver_listen', { nodeId, port }),
	/** Frees the receive port when the node goes away. */
	netReceiverRelease: (nodeId: string): Promise<void> => invoke('net_receiver_release', { nodeId }),
	/** Direct-IP receive stats (cumulative), or null when the node isn't running. */
	netReceiverStats: (
		nodeId: string
	): Promise<{
		bytes: number;
		packets: number;
		lost: number;
		channels: number;
		bufferMs: number;
		sampleRate: number;
		format: 'pcm-f32' | 'pcm-i16' | 'opus' | null;
		opusBitrate: number | null;
		opusApp: 'voip' | 'audio' | 'low-delay' | null;
	} | null> => invoke('net_receiver_stats', { nodeId }),
	/** Direct-IP send stats, or null when the node isn't running. */
	netSenderStats: (nodeId: string): Promise<{ bytes: number; packets: number } | null> => invoke('net_sender_stats', { nodeId }),
	/** Current room phase/code and connected peers, for restoring node UI on remount. */
	webrtcSessionState: (
		nodeId: string
	): Promise<{
		phase: 'idle' | 'hosting' | 'joining';
		roomCode: string | null;
		peers: { peerId: string; muted: boolean; name: string; channels: number[] }[];
	}> => invoke('webrtc_session_state', { nodeId })
};
