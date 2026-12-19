/** Mikrofon uten nettleserens stemmebehandling, som ødelegger tonehøyde og volum. */
export function micConstraints(deviceId?: string): MediaStreamConstraints {
  return {
    audio: {
      echoCancellation: false,
      noiseSuppression: false,
      autoGainControl: false,
      channelCount: 1,
      ...(deviceId ? { deviceId: { exact: deviceId } } : {}),
    },
    video: false,
  };
}

export interface Mic {
  stream: MediaStream;
  source: MediaStreamAudioSourceNode;
  /** Inngangsforsinkelse (s) hvis nettleseren oppgir den, ellers 0. */
  inputLatencySec: number;
  /** Innstillingene nettleseren faktisk brukte (Safari kan overstyre). */
  settings: MediaTrackSettings;
  stop(): void;
}

/** Ber om mikrofon (må kalles fra en brukerhandling) og kobler den til `ctx`. */
export async function openMic(ctx: AudioContext, deviceId?: string): Promise<Mic> {
  if (!navigator.mediaDevices?.getUserMedia) {
    throw new Error("Nettleseren har ikke mikrofontilgang (trenger https eller localhost).");
  }
  const stream = await navigator.mediaDevices.getUserMedia(micConstraints(deviceId));
  const track = stream.getAudioTracks()[0];
  const settings = track?.getSettings() ?? {};
  const source = ctx.createMediaStreamSource(stream);
  const latency = (settings as { latency?: number }).latency;
  return {
    stream,
    source,
    settings,
    inputLatencySec: typeof latency === "number" && Number.isFinite(latency) ? latency : 0,
    stop() {
      source.disconnect();
      for (const t of stream.getTracks()) t.stop();
    },
  };
}
