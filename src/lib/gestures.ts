import { VRMHumanBoneName as B } from "@pixiv/three-vrm";

/** The names are shared with `companion.rs`. */
export type Emotion = "happy" | "sad" | "angry" | "surprised" | "relaxed" | "shy";
export type Gesture = "wave" | "nod" | "shake" | "laugh" | "shrug" | "think" | "cheer" | "bow" | "stretch" | "hair" | "peek";

export type Turn = [x: number, y: number, z: number];

/** Bone rotations of one frame, for a model that faces the viewer (+Z) with arms stored spread. */
export class Rig {
  bones = new Map<B, Turn>();
  /** Height of a hop, metres. */
  lift = 0;
  /** 0 is an open right hand, 1 a relaxed one. */
  curl = 1;

  set(bone: B, x: number, y: number, z: number) {
    this.bones.set(bone, [x, y, z]);
  }
  /** Moves a bone towards a pose; weight 1 is all the way. */
  to(bone: B, x: number, y: number, z: number, weight: number) {
    const b = this.bones.get(bone) ?? [0, 0, 0];
    this.bones.set(bone, [b[0] + (x - b[0]) * weight, b[1] + (y - b[1]) * weight, b[2] + (z - b[2]) * weight]);
  }
  add(bone: B, x: number, y: number, z: number) {
    const b = this.bones.get(bone) ?? [0, 0, 0];
    this.bones.set(bone, [b[0] + x, b[1] + y, b[2] + z]);
  }
}

/** A hand at the chin, the other arm supporting it. */
export function ponder(r: Rig, w: number) {
  r.to(B.RightUpperArm, -0.55, 0.25, 1.32, w);
  r.to(B.RightLowerArm, 0, 2.25, 0.25, w);
  r.to(B.LeftUpperArm, -0.3, -0.1, -1.3, w);
  r.to(B.LeftLowerArm, 0, -1.35, -1.05, w);
  r.add(B.Head, 0.04 * w, -0.06 * w, 0.07 * w);
}

/** Seconds a gesture takes and what it does: `w` fades in and out, `s` is seconds since the start. */
export const GESTURES: Record<Gesture, { time: number; run: (r: Rig, w: number, s: number) => void }> = {
  wave: {
    time: 2.6,
    run(r, w, s) {
      r.to(B.RightUpperArm, 0.04, 0, 0.45, w);
      r.to(B.RightLowerArm, 0, 0, -1.95 + Math.sin(s * 11) * 0.28, w);
      r.add(B.Head, 0, 0, 0.08 * w);
      r.curl = 1 - w;
    },
  },
  nod: { time: 1.3, run: (r, w, s) => r.add(B.Head, Math.sin(s * 10) * 0.16 * w + 0.05 * w, 0, 0) },
  shake: { time: 1.5, run: (r, w, s) => r.add(B.Head, 0.03 * w, Math.sin(s * 9) * 0.26 * w, 0) },
  laugh: {
    time: 2.4,
    run(r, w, s) {
      const shake = Math.sin(s * 19) * w;
      r.add(B.Spine, 0.07 * w + shake * 0.012, 0, 0);
      r.add(B.Head, -0.1 * w + shake * 0.03, 0, 0.06 * w);
      r.add(B.LeftShoulder, 0, 0, (0.07 + shake * 0.03) * w);
      r.add(B.RightShoulder, 0, 0, -(0.07 + shake * 0.03) * w);
      r.to(B.RightUpperArm, -0.6, 0.3, 1.25, w);
      r.to(B.RightLowerArm, 0, 2.35, 0.2, w);
    },
  },
  shrug: {
    time: 2,
    run(r, w) {
      r.add(B.LeftShoulder, 0, 0, 0.2 * w);
      r.add(B.RightShoulder, 0, 0, -0.2 * w);
      r.to(B.LeftUpperArm, 0.1, 0, -1.12, w);
      r.to(B.RightUpperArm, 0.1, 0, 1.12, w);
      r.to(B.LeftLowerArm, 0, -1.5, 0.8, w);
      r.to(B.LeftHand, -1.1, 0, 0.2, w);
      r.to(B.RightLowerArm, 0, 1.5, -0.8, w);
      r.to(B.RightHand, -1.1, 0, -0.2, w);
      r.add(B.Head, 0.02 * w, 0, -0.16 * w);
      r.curl = 1 - w * 0.6;
    },
  },
  think: { time: 3.4, run: (r, w) => ponder(r, w) },
  cheer: {
    time: 2.4,
    run(r, w, s) {
      const beat = Math.abs(Math.sin(s * 6.5));
      r.to(B.LeftUpperArm, 0, 0, 0.85 + beat * 0.15, w);
      r.to(B.RightUpperArm, 0, 0, -0.85 - beat * 0.15, w);
      r.to(B.LeftLowerArm, 0, -0.1, 0.45, w);
      r.to(B.RightLowerArm, 0, 0.1, -0.45, w);
      r.add(B.Head, -0.08 * w, 0, 0);
      r.lift = beat * 0.045 * w;
    },
  },
  bow: {
    time: 2.2,
    run(r, w) {
      r.add(B.Spine, 0.3 * w, 0, 0);
      r.add(B.Chest, 0.16 * w, 0, 0);
      r.add(B.Head, 0.16 * w, 0, 0);
    },
  },
  stretch: {
    time: 4,
    run(r, w, s) {
      r.to(B.LeftUpperArm, 0, 0, 1.2, w);
      r.to(B.RightUpperArm, 0, 0, -1.2, w);
      r.to(B.LeftLowerArm, 0, -0.1, 0.55, w);
      r.to(B.RightLowerArm, 0, 0.1, -0.55, w);
      r.add(B.Spine, -0.07 * w, 0, Math.sin(s * 1.5) * 0.08 * w);
      r.add(B.Head, -0.12 * w, 0, 0);
    },
  },
  /** Tucks hair behind an ear. */
  hair: {
    time: 2.8,
    run(r, w, s) {
      r.to(B.LeftUpperArm, -0.5, -0.1, -0.75, w);
      r.to(B.LeftLowerArm, 0, -2.3 + Math.sin(s * 3) * 0.06, 0.35, w);
      r.add(B.Head, 0.06 * w, 0, -0.14 * w);
    },
  },
  /** Leans in to look at the viewer. */
  peek: {
    time: 3,
    run(r, w) {
      r.add(B.Spine, 0.12 * w, 0, 0.07 * w);
      r.add(B.Head, -0.08 * w, 0, 0.16 * w);
      r.to(B.LeftUpperArm, 0.45, 0, -1.2, w);
      r.to(B.RightUpperArm, 0.45, 0, 1.2, w);
    },
  },
};
