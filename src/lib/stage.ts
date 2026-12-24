import { VRM, VRMExpressionPresetName as Face, VRMHumanBoneName as B, VRMLoaderPlugin, VRMUtils } from "@pixiv/three-vrm";
import * as THREE from "three";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";
import { Emotion, Gesture, GESTURES, ponder, Rig, Turn } from "./gestures";

export type Mood = "idle" | "listening" | "thinking" | "speaking";

const EMOTIONS: Emotion[] = ["happy", "sad", "angry", "surprised", "relaxed", "shy"];
/** Small things she does when nothing happens. */
const PASTIMES: Gesture[] = ["hair", "peek", "stretch"];
/** Without company for this long she gets drowsy. */
const DROWSY_AFTER = 240;

const FINGERS = (["Index", "Middle", "Ring", "Little"] as const).flatMap((f) => (["Proximal", "Intermediate", "Distal"] as const).map((j) => `${f}${j}` as const));

/** Moves `value` towards `target`; frame-rate independent. */
const ease = (value: number, target: number, speed: number, dt: number) => value + (target - value) * (1 - Math.exp(-speed * dt));

/** Draws one character and animates it from the current mood and loudness. */
export class Stage {
  mood: Mood = "idle";
  level = 0;
  private renderer: THREE.WebGLRenderer;
  private scene = new THREE.Scene();
  private camera = new THREE.PerspectiveCamera(24, 1, 0.1, 20);
  private vrm: VRM | null = null;
  private gaze = new THREE.Object3D();
  private size = 1;
  private head = { height: 1.4, top: 1.6 };
  private pose = { mouth: 0, tilt: 0, nod: 0, turn: 0, talk: 0, ponder: 0, stance: 0, sleep: 0 };
  private feeling = { happy: 0, sad: 0, angry: 0, surprised: 0, relaxed: 0, shy: 0 };
  private emotion: { name: Emotion; until: number } | null = null;
  private gesture: { name: Gesture; s: number } | null = null;
  private queue: Gesture[] = [];
  private current = new Map<B, Turn>();
  private stance = { next: 6, side: 1 };
  private pastime = 14;
  private company = 0;
  private blink = { next: 2, t: -1 };
  private glance = { next: 1, x: 0, y: 0 };
  private last = performance.now();
  private time = 0;
  private frame = 0;
  private loads = 0;
  private pointer: { x: number; y: number } | null = null;

  constructor(private canvas: HTMLCanvasElement) {
    this.renderer = new THREE.WebGLRenderer({ canvas, alpha: true, antialias: true });
    this.renderer.setPixelRatio(Math.min(devicePixelRatio, 2));
    const key = new THREE.DirectionalLight(0xfff1dc, 2.2);
    key.position.set(1, 2, 2.5);
    this.scene.add(key, new THREE.AmbientLight(0xdfeaf5, 1.1), this.gaze);
    this.resize();
    this.frame = requestAnimationFrame(this.tick);
  }

  async load(bytes: ArrayBuffer) {
    const turn = ++this.loads;
    const loader = new GLTFLoader();
    loader.register((parser) => new VRMLoaderPlugin(parser));
    const gltf = await loader.parseAsync(bytes, "");
    const vrm = gltf.userData.vrm as VRM | undefined;
    if (!vrm) throw new Error("В файле нет персонажа VRM");
    if (turn !== this.loads) return VRMUtils.deepDispose(vrm.scene); // a newer choice won
    VRMUtils.removeUnnecessaryVertices(gltf.scene);
    VRMUtils.rotateVRM0(vrm);
    vrm.scene.traverse((o) => (o.frustumCulled = false));
    if (vrm.lookAt) vrm.lookAt.target = this.gaze;
    this.clear();
    this.vrm = vrm;
    this.scene.add(vrm.scene);
    vrm.scene.updateMatrixWorld(true);
    const head = vrm.humanoid.getNormalizedBoneNode("head")?.getWorldPosition(new THREE.Vector3());
    const top = new THREE.Box3().setFromObject(vrm.scene).max.y;
    this.head = { height: head?.y ?? top * 0.9, top };
    // Take the resting pose first, then let hair and clothes start from there without a jolt.
    this.animate(vrm, 0);
    vrm.scene.updateMatrixWorld(true);
    vrm.springBoneManager?.reset();
    this.frameCamera();
  }

  private clear() {
    if (!this.vrm) return;
    this.scene.remove(this.vrm.scene);
    VRMUtils.deepDispose(this.vrm.scene);
    this.vrm = null;
  }

  resize() {
    const { clientWidth: w, clientHeight: h } = this.canvas.parentElement ?? this.canvas;
    if (!w || !h) return;
    this.renderer.setSize(w, h, false);
    this.camera.aspect = w / h;
    this.frameCamera();
  }

  /** Eyes follow the pointer: both coordinates from -1 to 1, or null to look around freely. */
  lookAt(pointer: { x: number; y: number } | null) {
    this.pointer = pointer;
    if (pointer) this.company = this.time;
  }

  /** Shows an emotion or plays a gesture by its tag; unknown tags are ignored. */
  play(tag: string) {
    this.company = this.time;
    if (EMOTIONS.includes(tag as Emotion)) this.emotion = { name: tag as Emotion, until: this.time + 6 };
    else if (Object.hasOwn(GESTURES, tag) && this.queue.length < 3) this.queue.push(tag as Gesture);
  }

  /** What is under a point given in the canvas's own pixels. */
  partAt(x: number, y: number): "head" | "body" | null {
    const bone = this.vrm?.humanoid.getNormalizedBoneNode("head");
    if (!bone) return null;
    const { clientWidth: w, clientHeight: h } = this.canvas;
    const at = (v: THREE.Vector3) => (v.project(this.camera), { x: ((v.x + 1) / 2) * w, y: ((1 - v.y) / 2) * h });
    const neck = at(bone.getWorldPosition(new THREE.Vector3()));
    const feet = at(new THREE.Vector3(0, 0, 0));
    const height = feet.y - neck.y;
    if (Math.abs(x - neck.x) > height * 0.24) return null;
    return y < neck.y ? (neck.y - y < height * 0.24 ? "head" : null) : "body";
  }

  /** A still portrait as a JPEG data URL. */
  snapshot() {
    this.scene.background = new THREE.Color(0x8fa3b5);
    this.renderer.render(this.scene, this.camera);
    const url = this.canvas.toDataURL("image/jpeg", 0.88);
    this.scene.background = null;
    return url;
  }

  /** Size 1 shows the whole body from edge to edge, more comes closer. */
  setSize(size: number) {
    this.size = size;
    this.frameCamera();
  }

  /** Coming closer keeps the top of the head in view. */
  private frameCamera() {
    // A narrow window would cut the arms off, so step back until the body fits by width too.
    const wide = 0.62 / this.camera.aspect;
    const visible = this.head.top * (this.size <= 1 ? Math.max(1.08 / this.size, wide) : Math.max(1.08, wide) / this.size);
    const distance = visible / 2 / Math.tan((this.camera.fov * Math.PI) / 360);
    const y = this.size > 1 ? this.head.top + visible * 0.04 - visible / 2 : visible / 2 - this.head.top * 0.03;
    this.camera.position.set(0, y, distance);
    this.camera.lookAt(0, y, 0);
    this.camera.updateProjectionMatrix();
  }

  private tick = () => {
    this.frame = requestAnimationFrame(this.tick);
    const now = performance.now();
    // Thirty frames a second are enough and leave the graphics card to games.
    if (now - this.last < 31) return;
    const dt = Math.min((now - this.last) / 1000, 0.1);
    this.last = now;
    if (!this.canvas.clientWidth || document.hidden) return; // another section is open
    this.time += dt;
    if (this.vrm) this.animate(this.vrm, dt);
    this.renderer.render(this.scene, this.camera);
  };

  private animate(vrm: VRM, dt: number) {
    const t = this.time;
    const p = this.pose;
    const f = this.feeling;
    const speaking = this.level > 0.02;
    const mood = speaking ? "speaking" : this.mood;
    if (mood !== "idle") this.company = t;
    const quiet = mood === "idle" && !this.gesture && !this.queue.length;

    p.mouth = ease(p.mouth, speaking ? this.level : 0, 22, dt);
    p.talk = ease(p.talk, speaking ? 1 : 0, speaking ? 3 : 1.5, dt);
    p.ponder = ease(p.ponder, mood === "thinking" ? 1 : 0, 3.5, dt);
    p.tilt = ease(p.tilt, mood === "listening" ? 0.16 : 0, 4, dt);
    p.nod = ease(p.nod, mood === "listening" ? 0.05 : 0, 4, dt);
    p.sleep = ease(p.sleep, quiet && t - this.company > DROWSY_AFTER ? 1 : 0, 0.8, dt);

    // Feelings fade in and out; nobody's face switches.
    if (this.emotion && t > this.emotion.until && !speaking) this.emotion = null;
    const feels = this.emotion?.name;
    for (const name of EMOTIONS) f[name] = ease(f[name], feels === name ? 1 : 0, 5, dt);
    const calm = 1 - Math.min(1, f.happy + f.sad + f.angry + f.surprised + f.shy);

    if (t > this.glance.next) {
      this.glance = { next: t + 1.5 + Math.random() * 3.5, x: (Math.random() - 0.5) * 0.5, y: (Math.random() - 0.5) * 0.25 };
    }
    if (this.pointer) this.glance = { next: t + 0.6, x: this.pointer.x * 0.9, y: -this.pointer.y * 0.5 };
    this.gaze.position.x = ease(this.gaze.position.x, this.glance.x + p.ponder * 0.6 + f.shy * 1.2, 8, dt);
    this.gaze.position.y = ease(this.gaze.position.y, this.head.height + this.glance.y + p.ponder * 0.6 - (f.shy + f.sad) * 0.8, 8, dt);
    this.gaze.position.z = this.camera.position.z;
    p.turn = ease(p.turn, this.glance.x * 0.35, 2, dt);

    if (this.blink.t < 0 && t > this.blink.next) this.blink.t = 0;
    let lids = 0;
    if (this.blink.t >= 0) {
      this.blink.t += dt / 0.18;
      lids = Math.sin(Math.min(this.blink.t, 1) * Math.PI);
      if (this.blink.t >= 1) this.blink = { next: t + 1.5 + Math.random() * 4, t: -1 };
    }

    if (quiet && !p.sleep && t > this.pastime) {
      this.queue.push(PASTIMES[Math.floor(Math.random() * PASTIMES.length)]);
      this.pastime = t + 18 + Math.random() * 25;
    }
    if (!this.gesture && this.queue.length) this.gesture = { name: this.queue.shift()!, s: 0 };
    const doing = this.gesture?.name;

    const face = vrm.expressionManager;
    // Happy eyes are already closed in many models, so a blink on top would break them.
    const closed = Math.max(lids * (1 - f.happy), p.sleep * 0.75, doing === "stretch" ? 0.8 : 0);
    face?.setValue(Face.Blink, closed);
    face?.setValue(Face.Aa, Math.max(p.mouth * 0.85, doing === "laugh" ? 0.35 + 0.25 * Math.sin(t * 19) : 0));
    face?.setValue(Face.Ih, p.mouth * 0.3 * (0.5 + 0.5 * Math.sin(t * 11)));
    face?.setValue(Face.Oh, f.surprised * 0.45 * (1 - p.mouth));
    // A wide smile and a talking mouth pull the same vertices; leave room for speech.
    const room = 1 - p.mouth * 0.6;
    face?.setValue(Face.Happy, Math.max(f.happy * 0.75, f.shy * 0.3, doing === "laugh" ? 0.9 : 0) * room);
    face?.setValue(Face.Sad, Math.max(f.sad * 0.8, f.shy * 0.25) * room);
    face?.setValue(Face.Angry, f.angry * 0.7 * room);
    face?.setValue(Face.Surprised, f.surprised * 0.8 * room);
    face?.setValue(Face.Relaxed, Math.max(f.relaxed * 0.6, calm * (mood === "idle" ? 0.1 : 0.25)) * room);

    if (t > this.stance.next) this.stance = { next: t + 7 + Math.random() * 9, side: -this.stance.side };
    p.stance = ease(p.stance, this.stance.side, 1.6, dt);

    const r = this.rig(t);
    if (this.gesture) {
      const { time, run } = GESTURES[this.gesture.name];
      const s = (this.gesture.s += dt);
      const { smoothstep } = THREE.MathUtils;
      run(r, smoothstep(s, 0, 0.45) * (1 - smoothstep(s, time - 0.55, time)), s);
      if (s >= time) this.gesture = null;
    }
    this.apply(vrm, r, dt);
    vrm.update(dt);
  }

  /** The standing pose of this moment, before any gesture. */
  private rig(t: number) {
    const p = this.pose;
    const f = this.feeling;
    const r = new Rig();
    const breath = Math.sin(t * (1.6 - p.sleep * 0.6));
    const sway = Math.sin(t * 0.55);
    // Weight rests on one leg, the other knee gives a little.
    const lean = p.stance * 0.06;
    const left = Math.max(0, p.stance);
    const right = Math.max(0, -p.stance);
    r.set(B.Hips, 0, p.stance * 0.03, lean + sway * 0.008);
    r.set(B.LeftUpperLeg, -0.17 * left, 0.05, -lean + 0.03);
    r.set(B.LeftLowerLeg, 0.32 * left, 0, 0);
    r.set(B.LeftFoot, -0.1 * left, 0, 0);
    r.set(B.RightUpperLeg, -0.17 * right, -0.05, -lean - 0.03);
    r.set(B.RightLowerLeg, 0.32 * right, 0, 0);
    r.set(B.RightFoot, -0.1 * right, 0, 0);
    r.set(B.Spine, 0.01 + breath * 0.008 + f.sad * 0.07 - f.surprised * 0.06 + p.sleep * 0.05, sway * 0.02, -lean * 1.3 - sway * 0.01);
    r.set(B.Chest, breath * 0.012 - f.happy * 0.02, 0, -lean * 0.3);
    const down = p.nod + (f.sad + f.shy) * 0.2 + f.angry * 0.08 - f.surprised * 0.08 + p.sleep * 0.32;
    const tilt = p.tilt + f.shy * 0.12 + lean * 0.8 + p.sleep * 0.1;
    r.set(B.Neck, down * 0.4, p.turn * 0.4, tilt * 0.4);
    r.set(B.Head, down * 0.6 + p.talk * 0.035 * Math.sin(t * 4.3), p.turn * 0.6 + p.talk * 0.05 * Math.sin(t * 1.7), tilt * 0.6 + p.talk * 0.03 * Math.sin(t * 2.3));
    r.set(B.LeftShoulder, 0, 0, breath * 0.008 + f.surprised * 0.08 - f.sad * 0.05);
    r.set(B.RightShoulder, 0, 0, -breath * 0.008 - f.surprised * 0.08 + f.sad * 0.05);
    // Models are stored with arms spread; let them hang naturally and join in while she talks.
    const beat = (speed: number, phase: number) => p.talk * (0.5 + 0.5 * Math.sin(t * speed + phase));
    r.set(B.LeftUpperArm, 0.04 - beat(1.3, 2) * 0.12, 0, -1.28 - breath * 0.012 + f.happy * 0.05);
    r.set(B.LeftLowerArm, 0, -0.2 - beat(1.3, 2) * 0.7, 0);
    r.set(B.RightUpperArm, 0.04 - beat(1.9, 0) * 0.16, 0, 1.28 + breath * 0.012 - f.happy * 0.05);
    r.set(B.RightLowerArm, 0, 0.2 + beat(1.9, 0) * 1.05, 0);
    r.set(B.LeftHand, 0, 0, -0.06);
    r.set(B.RightHand, 0, 0, 0.06);
    if (p.ponder > 0.01) ponder(r, p.ponder);
    return r;
  }

  private apply(vrm: VRM, r: Rig, dt: number) {
    for (const joint of FINGERS) {
      const bend = joint.startsWith("Index") ? 0.2 : 0.32;
      r.set(B[`Left${joint}`], 0, 0, -bend);
      r.set(B[`Right${joint}`], 0, 0, bend * r.curl);
    }
    // VRM 0 models face the other way, which mirrors two of the three axes.
    const flip = vrm.meta.metaVersion === "0" ? -1 : 1;
    for (const [bone, goal] of r.bones) {
      const node = vrm.humanoid.getNormalizedBoneNode(bone);
      if (!node) continue;
      // A little inertia hides the seams between poses.
      const from = dt ? (this.current.get(bone) ?? goal) : goal;
      const now = goal.map((v, i) => ease(from[i], v, 16, dt)) as Turn;
      this.current.set(bone, now);
      node.rotation.set(now[0] * flip, now[1], now[2] * flip);
    }
    vrm.scene.position.y = r.lift;
  }

  dispose() {
    this.loads++;
    cancelAnimationFrame(this.frame);
    this.clear();
    this.renderer.dispose();
  }
}
