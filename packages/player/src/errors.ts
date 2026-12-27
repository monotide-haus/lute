/** The errors more than one module of the player fails with. */
import { Schema } from "effect";

/** A save of another project, runtime program or save format. */
export class SaveIncompatible extends Schema.TaggedError<SaveIncompatible>()("SaveIncompatible", {
  message: Schema.String,
  /** The slot it was read from; absent for a save the host passed to `restore`. */
  slot: Schema.optionalKey(Schema.String),
}) {}
