import { Room, RoomEvent, Track, type Participant } from 'livekit-client';
import { create } from 'zustand';
import { desktop } from '../../shared/api/desktop';
import type { CallView } from '../../shared/realtime/protocol';

type MediaState = {
  callId: string;
  kind: CallView['media_kind'];
  phase: 'waiting' | 'connecting' | 'connected' | 'reconnecting' | 'failed' | 'stopped';
  microphone: boolean;
  camera: boolean;
  sharing: boolean;
  devices: Partial<Record<MediaDeviceKind, string>>;
  videos: Track[];
  playbackBlocked: boolean;
};

const RELAY_WATCH_MS = 750;

export const useRtcMedia = create<{ current: MediaState | null }>(() => ({ current: null }));

export class MediaSession {
  private room: Room | null = null;
  private callId: string | null = null;
  private generation = 0;
  private suspended = false;
  private relayRecoveryAttempted = false;
  private relayWatch: ReturnType<typeof setTimeout> | undefined;
  private capture = { microphone: false, camera: false };
  private selectingDevice: MediaDeviceKind | null = null;
  private readonly audio = new Map<Track, HTMLMediaElement>();

  private update(next: Partial<Omit<MediaState, 'callId'>>) {
    const current = useRtcMedia.getState().current;
    if (current && current.callId === this.callId) useRtcMedia.setState({ current: { ...current, ...next } });
  }

  private syncLocalCapture(room: Room) {
    if (this.room !== room) return;
    const participant = room.localParticipant;
    const camera = participant.getTrackPublication(Track.Source.Camera)?.track?.mediaStreamTrack;
    const microphone = participant.isMicrophoneEnabled;
    if (this.callId && useRtcMedia.getState().current?.microphone !== microphone) {
      void desktop().rtc.microphoneState(this.callId, microphone).catch(() => {});
    }
    this.update({
      microphone,
      camera: camera?.readyState === 'live' && camera.enabled,
      sharing: participant.isScreenShareEnabled,
    });
  }

  prepare(callId: string, kind: CallView['media_kind'], phase: 'waiting' | 'connecting') {
    this.callId = callId;
    this.generation = 0;
    this.suspended = false;
    this.capture = { microphone: false, camera: false };
    useRtcMedia.setState({ current: { callId, kind, phase, microphone: false, camera: false, sharing: false, devices: {}, videos: [], playbackBlocked: false } });
  }

  async connect(callId: string, generation: number) {
    if (this.callId !== callId || this.suspended || generation <= this.generation) return;
    const reconnecting = this.generation > 0;
    this.generation = generation;
    this.relayRecoveryAttempted = false;
    await this.openRoom(callId, generation, reconnecting);
  }

  private async openRoom(callId: string, generation: number, reconnecting: boolean) {
    const previous = this.room;
    const capture = this.capture;
    const devices = useRtcMedia.getState().current?.devices;
    clearTimeout(this.relayWatch);
    this.selectingDevice = null;
    this.detachAll();
    this.update({ phase: reconnecting ? 'reconnecting' : 'connecting',
      microphone: false, camera: false, sharing: false, videos: [], playbackBlocked: false });
    const room = new Room({
      adaptiveStream: { pauseVideoInBackground: false },
      publishDefaults: { stopMicTrackOnMute: true },
      audioCaptureDefaults: { deviceId: devices?.audioinput },
      videoCaptureDefaults: { deviceId: devices?.videoinput },
    });
    this.room = room;
    room.on(RoomEvent.TrackSubscribed, (track) => {
      if (this.room !== room) return;
      if (track.kind === Track.Kind.Video) {
        const videos = useRtcMedia.getState().current?.videos ?? [];
        if (!videos.includes(track)) this.update({ videos: [...videos, track] });
        return;
      }
      if (track.kind !== Track.Kind.Audio || this.audio.has(track)) return;
      const element = track.attach();
      element.dataset.rtcRemoteAudio = '';
      document.body.append(element);
      this.audio.set(track, element);
      void element.play().catch(() => {
        if (this.room === room) this.update({ playbackBlocked: true });
      });
    });
    room.on(RoomEvent.TrackUnsubscribed, track => {
      if (this.room !== room) return;
      if (track.kind === Track.Kind.Video) this.update({ videos: (useRtcMedia.getState().current?.videos ?? []).filter(item => item !== track) });
      else this.detach(track);
    });
    const syncLocalCapture = () => this.syncLocalCapture(room);
    const syncLocalMute = (_publication: unknown, participant: Participant) => {
      if (participant === room.localParticipant) syncLocalCapture();
    };
    room.on(RoomEvent.LocalTrackPublished, syncLocalCapture);
    room.on(RoomEvent.LocalTrackUnpublished, syncLocalCapture);
    room.on(RoomEvent.TrackMuted, syncLocalMute);
    room.on(RoomEvent.TrackUnmuted, syncLocalMute);
    room.on(RoomEvent.ActiveDeviceChanged, (kind, deviceId) => {
      if (this.room === room) this.update({ devices: { ...useRtcMedia.getState().current?.devices, [kind]: deviceId } });
    });
    room.on(RoomEvent.Reconnecting, () => { if (this.room === room) this.update({ phase: 'reconnecting' }); });
    room.on(RoomEvent.Reconnected, () => { if (this.room === room) this.update({ phase: 'connected' }); });
    room.on(RoomEvent.AudioPlaybackStatusChanged, () => {
      if (this.room === room) this.update({ playbackBlocked: !room.canPlaybackAudio });
    });
    room.on(RoomEvent.Disconnected, () => {
      if (this.room !== room) return;
      clearTimeout(this.relayWatch);
      this.room = null;
      this.detachAll();
      void desktop().rtc.release(callId).catch(() => {});
      this.update({ phase: 'failed', microphone: false, camera: false, sharing: false, videos: [], playbackBlocked: false });
    });
    try {
      if (previous) await previous.disconnect();
      if (this.room !== room) return;
      const grant = await desktop().rtc.authorize(callId, 'connect');
      if (this.room !== room) return;
      if (!grant.ok || !grant.data || grant.data.room_generation !== generation) throw new Error('Media authorization failed');
      await room.connect(grant.data.url, grant.data.token);
      if (this.room !== room) {
        await room.disconnect();
        return;
      }
      void this.playAudio().catch(() => {});
      if (capture.microphone) await this.microphone(true).catch(() => this.syncLocalCapture(room));
      if (this.room !== room) return;
      if (capture.camera) await this.camera(true).catch(() => this.syncLocalCapture(room));
      if (this.room !== room) return;
      this.update({ phase: 'connected', playbackBlocked: !room.canPlaybackAudio });
      if (devices?.audiooutput) {
        await this.selectDevice('audiooutput', devices.audiooutput).catch(() => {
          if (this.room === room) this.update({ devices: { ...useRtcMedia.getState().current?.devices, audiooutput: undefined } });
        });
      }
      if (this.room === room && !this.relayRecoveryAttempted) this.watchRelay(room, callId, generation);
    } catch {
      if (this.room !== room) return;
      this.room = null;
      this.detachAll();
      void room.disconnect().catch(() => {});
      void desktop().rtc.release(callId).catch(() => {});
      this.update({ phase: 'failed', microphone: false, camera: false, sharing: false, videos: [] });
    }
  }

  private watchRelay(room: Room, callId: string, generation: number) {
    let previousPair: string | undefined;
    const sample = async () => {
      if (this.room !== room || this.suspended) return;
      const track = this.audio.keys().next().value ?? useRtcMedia.getState().current?.videos[0] ??
        room.localParticipant.getTrackPublication(Track.Source.Microphone)?.track ??
        room.localParticipant.getTrackPublication(Track.Source.Camera)?.track;
      const stats = room.state === 'connected'
        ? await track?.getRTCStatsReport().catch(() => undefined)
        : undefined;
      if (this.room !== room || this.suspended) return;
      let disconnectedPair: string | undefined;
      if (stats && room.state === 'connected') {
        stats.forEach(entry => {
          if (entry.type !== 'transport' || !entry.selectedCandidatePairId ||
              (entry.iceState !== 'disconnected' && entry.iceState !== 'failed')) return;
          const pair = stats.get(entry.selectedCandidatePairId);
          if (stats.get(pair?.localCandidateId)?.candidateType === 'relay') disconnectedPair = entry.selectedCandidatePairId;
        });
      }
      if (disconnectedPair && disconnectedPair === previousPair) {
        this.relayRecoveryAttempted = true;
        await this.openRoom(callId, generation, true);
        return;
      }
      previousPair = disconnectedPair;
      this.relayWatch = setTimeout(() => void sample(), RELAY_WATCH_MS);
    };
    this.relayWatch = setTimeout(() => void sample(), RELAY_WATCH_MS);
  }

  async playAudio() {
    const room = this.room;
    if (!room) return;
    try {
      await room.startAudio();
      if (this.room === room) this.update({ playbackBlocked: false });
    } catch (error) {
      if (this.room === room) this.update({ playbackBlocked: true });
      throw error;
    }
  }

  async microphone(enabled: boolean) {
    if (this.selectingDevice === 'audioinput') throw new Error('Microphone switch in progress');
    const room = this.room;
    const callId = this.callId;
    if (!room || !callId) return;
    if (enabled) {
      const permission = await desktop().rtc.authorize(callId, 'microphone');
      if (!permission.ok) throw new Error('Microphone authorization failed');
      if (this.room !== room) return;
    }
    await room.localParticipant.setMicrophoneEnabled(enabled);
    if (this.room === room) this.capture = { ...this.capture, microphone: room.localParticipant.isMicrophoneEnabled };
    this.syncLocalCapture(room);
  }

  async camera(enabled: boolean) {
    if (this.selectingDevice === 'videoinput') throw new Error('Camera switch in progress');
    const room = this.room;
    const callId = this.callId;
    if (!room || !callId || useRtcMedia.getState().current?.kind !== 'video') return;
    if (enabled) {
      const permission = await desktop().rtc.authorize(callId, 'camera');
      if (!permission.ok) throw new Error('Camera authorization failed');
      if (this.room !== room) return;
      await room.localParticipant.setCameraEnabled(true);
    } else {
      const track = room.localParticipant.getTrackPublication(Track.Source.Camera)?.track;
      if (track) await room.localParticipant.unpublishTrack(track, true);
    }
    if (this.room === room) this.capture = { ...this.capture, camera: room.localParticipant.isCameraEnabled };
    this.syncLocalCapture(room);
  }

  async selectDevice(kind: MediaDeviceKind, deviceId: string) {
    const room = this.room;
    const current = useRtcMedia.getState().current;
    if (!room || current?.phase !== 'connected' || this.selectingDevice !== null ||
        (kind === 'videoinput' && current.kind !== 'video')) {
      throw new Error('Call media is unavailable');
    }
    const isCamera = kind === 'videoinput';
    const isOutput = kind === 'audiooutput';
    const publication = isOutput ? undefined : room.localParticipant.getTrackPublication(
      isCamera ? Track.Source.Camera : Track.Source.Microphone,
    );
    const currentTrack = publication?.track;
    const activelyCapturing = Boolean(currentTrack && !publication?.isMuted);
    const restartCamera = isCamera && activelyCapturing;
    const previousOutput = isOutput ? room.getActiveDevice('audiooutput') ?? 'default' : undefined;
    let attemptedOutput = false;
    this.selectingDevice = kind;
    try {
      if (isOutput || activelyCapturing) {
        const purpose = isOutput ? 'speaker' : isCamera ? 'camera' : 'microphone';
        const permission = await desktop().rtc.authorize(current.callId, purpose);
        if (!permission.ok || this.room !== room) throw new Error('Device authorization failed');
      }
      if (restartCamera && currentTrack) {
        await room.localParticipant.unpublishTrack(currentTrack, true);
      }
      if (this.room !== room) throw new Error('Call media is unavailable');
      attemptedOutput = isOutput;
      if (!(await room.switchActiveDevice(kind, deviceId))) throw new Error('Device switch failed');
      if (restartCamera && this.room === room) {
        const published = await room.localParticipant.setCameraEnabled(true);
        if (!published?.track) throw new Error('Camera was not published');
        this.syncLocalCapture(room);
      }
      if (this.room === room) this.update({ devices: { ...useRtcMedia.getState().current?.devices, [kind]: deviceId } });
    } catch (error) {
      if (attemptedOutput && previousOutput && this.room === room) {
        await room.switchActiveDevice('audiooutput', previousOutput).catch(() => {});
      }
      if (this.room === room && currentTrack?.mediaStreamTrack.readyState === 'ended') {
        await room.localParticipant.unpublishTrack(currentTrack, true).catch(() => {});
        this.syncLocalCapture(room);
      }
      throw error;
    } finally {
      if (this.room === room) this.selectingDevice = null;
    }
  }

  async displaySources() {
    if (!this.room || !this.callId || useRtcMedia.getState().current?.kind !== 'video') return [];
    return desktop().rtc.displaySources(this.callId);
  }

  async shareDisplay(source: string | null) {
    const room = this.room;
    const callId = this.callId;
    if (!room || !callId || useRtcMedia.getState().current?.kind !== 'video') return;
    if (source !== null) {
      if (!(await desktop().rtc.prepareDisplay(callId, source))) throw new Error('Display authorization failed');
      if (this.room !== room) return;
      await room.localParticipant.setScreenShareEnabled(true, { audio: false });
    } else {
      const track = room.localParticipant.getTrackPublication(Track.Source.ScreenShare)?.track;
      if (track) await room.localParticipant.unpublishTrack(track, true);
    }
    this.syncLocalCapture(room);
  }

  private detach(track: Track) {
    const element = this.audio.get(track);
    if (!element) return;
    track.detach(element);
    element.remove();
    this.audio.delete(track);
  }

  private detachAll() {
    for (const track of this.audio.keys()) this.detach(track);
  }

  private disconnectCurrent() {
    const callId = this.callId;
    const room = this.room;
    this.room = null;
    clearTimeout(this.relayWatch);
    this.detachAll();
    if (room) void room.disconnect().catch(() => {});
    if (callId) void desktop().rtc.release(callId).catch(() => {});
  }

  suspend() {
    this.suspended = true;
    this.disconnectCurrent();
    this.update({ phase: 'stopped', microphone: false, camera: false, sharing: false, videos: [], playbackBlocked: false });
  }

  stop() {
    const callId = this.callId;
    this.disconnectCurrent();
    this.callId = null;
    if (callId && useRtcMedia.getState().current?.callId === callId) useRtcMedia.setState({ current: null });
  }
}
