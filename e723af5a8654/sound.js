// The mixer. Voices go through one chain with the effects for rooms and water,
// as in crates/mac/native/sound.m.

// Seconds in which a change of volume is not heard as a click.
const SMOOTH = 0.01;

// A room that answers with noise which fades within some seconds. The Mac has
// ready-made rooms instead, so these only come close.
class Room {
  constructor(audio, seconds) {
    const buffer = audio.createBuffer(2, Math.ceil(audio.sampleRate * seconds), audio.sampleRate);
    for (let side = 0; side < 2; side++) {
      const samples = buffer.getChannelData(side);
      // A thousandth is left at the end.
      for (let i = 0; i < samples.length; i++) samples[i] = (Math.random() * 2 - 1) * 1000 ** (-i / samples.length);
    }
    [this.input, this.output, this.dry, this.wet] = [1, 1, 1, 0].map((gain) => new GainNode(audio, { gain }));
    this.echo = new ConvolverNode(audio, { buffer });
    this.input.connect(this.dry).connect(this.output);
    this.echo.connect(this.wet).connect(this.output);
    this.part = 0;
  }
  set(part) {
    if (part === this.part) return;
    // Without an echo there is no need to work one out.
    if (!this.part) this.input.connect(this.echo);
    if (!part) this.input.disconnect(this.echo);
    this.part = part;
    this.dry.gain.value = 1 - part;
    this.wet.gain.value = part;
  }
}

export class Sound {
  // Browsers only allow this after a click.
  constructor(musicEnded) {
    this.audio = new AudioContext();
    this.bus = new GainNode(this.audio);
    this.muffle = new BiquadFilterNode(this.audio, { type: "highshelf", frequency: 1000, gain: 0 });
    this.rooms = [0.5, 1.2, 2].map((seconds) => new Room(this.audio, seconds));
    this.output = new GainNode(this.audio);
    let last = this.bus.connect(this.muffle);
    for (const room of this.rooms) {
      last.connect(room.input);
      last = room.output;
    }
    last.connect(this.output).connect(this.audio.destination);
    this.clips = new Map();
    this.voices = new Map();
    this.music = new Audio();
    this.music.onended = musicEnded;
    // Safari lets only those play later that were asked to within the click.
    this.music.play().catch(() => {});
    this.track = 0;
  }
  // A hidden page makes no noise.
  pause(paused) {
    if (paused) {
      this.audio.suspend();
      this.music.pause();
    } else {
      this.audio.resume();
      if (this.track && !this.music.ended) this.music.play().catch(() => {});
    }
  }
  play({ voices, echo, music, track, clips }) {
    for (const { id, wav } of clips) {
      // Some mods have files that nothing can play.
      this.audio.decodeAudioData(wav.buffer).then((clip) => this.clips.set(id, clip), () => {});
    }
    const [water, stone, hall] = echo;
    this.muffle.gain.value = -30 * water;
    [0.3 * water, stone, hall].forEach((part, i) => this.rooms[i].set(part));

    const heard = new Set();
    for (let i = 0; i < voices.length; i += 6) {
      const [id, clip, endless, since, gain, pan] = voices.subarray(i, i + 6);
      heard.add(id);
      const voice = this.voices.get(id) ?? this.begin(id, this.clips.get(clip), endless, since, gain, pan);
      if (!voice) continue;
      const now = this.audio.currentTime;
      if (voice.now.gain !== gain) voice.volume.gain.setTargetAtTime(gain, now, SMOOTH);
      if (voice.now.pan !== pan) voice.side.pan.setTargetAtTime(pan, now, SMOOTH);
      voice.now = { gain, pan };
    }
    for (const [id, voice] of this.voices) {
      if (heard.has(id)) continue;
      voice.source.stop();
      voice.side.disconnect();
      this.voices.delete(id);
    }
    this.playMusic(music, track);
  }
  // Nothing if the clip isn't ready yet, or over already.
  begin(id, clip, endless, since, gain, pan) {
    if (!clip) return;
    // Shorter than that is only the time until the next picture.
    const from = endless || since < 0.25 ? 0 : since;
    if (from >= clip.duration) return;
    const source = new AudioBufferSourceNode(this.audio, { buffer: clip, loop: !!endless });
    // A clip with two sides becomes one before it gets its place.
    const volume = new GainNode(this.audio, { gain, channelCount: 1, channelCountMode: "explicit" });
    const side = new StereoPannerNode(this.audio, { pan });
    source.connect(volume).connect(side).connect(this.bus);
    source.start(0, from);
    const voice = { source, volume, side, now: { gain, pan } };
    this.voices.set(id, voice);
    return voice;
  }
  playMusic([id, volume], track) {
    if (id !== this.track) {
      this.track = id;
      this.music.pause();
      URL.revokeObjectURL(this.music.src);
      if (track.length) {
        this.music.src = URL.createObjectURL(new Blob([track], { type: "audio/mpeg" }));
        this.music.play().catch((e) => console.warn(`Music: ${e.message}`));
      } else this.music.removeAttribute("src");
    }
    if (this.music.volume !== volume) this.music.volume = Math.min(Math.max(volume, 0), 1);
  }
}
