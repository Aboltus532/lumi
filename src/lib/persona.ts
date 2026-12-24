import { avatarModel, getSettings, personaCreate, personaKeep } from "./api";

/** Draws the chosen character out of sight and returns a JPEG in base64, or "" when it cannot be drawn. */
async function portrait(): Promise<string> {
  const { Stage } = await import("./stage");
  const box = document.createElement("div");
  box.style.cssText = "position:fixed;left:-2000px;top:0;width:448px;height:672px";
  const canvas = box.appendChild(document.createElement("canvas"));
  document.body.append(box);
  let stage: InstanceType<typeof Stage> | null = null;
  try {
    stage = new Stage(canvas);
    await stage.load(await avatarModel());
    return stage.snapshot().split(",")[1] ?? "";
  } catch {
    return ""; // the model will get a description in words
  } finally {
    stage?.dispose();
    box.remove();
  }
}

export const createPersona = async (hint = "") => personaCreate(await portrait(), hint);

/** Gives a newly chosen character a personality, unless the feature is off or she already has one. */
export async function ensurePersona(character: string, onStart: () => void) {
  const { persona } = await getSettings();
  if (!persona.enabled || persona.texts[character]) return;
  onStart();
  const { text } = await createPersona();
  await personaKeep(character, text, false);
}
