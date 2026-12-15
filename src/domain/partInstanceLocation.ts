import type { PartInstance } from "./types";

export function partInstanceSubsystemId(part: Pick<PartInstance, "location" | "intendedSubsystemId">) {
  return part.location.kind === "installed" ? part.location.subsystemId : part.intendedSubsystemId;
}

export function partInstanceMechanismId(part: Pick<PartInstance, "location" | "intendedMechanismId">) {
  return part.location.kind === "installed" ? part.location.mechanismId : part.intendedMechanismId;
}

// Installed placement can differ from the intended destination. Update only the affected links.
export function applyMechanismPlacement(part: PartInstance, mechanismId: string, subsystemId: string | null): PartInstance {
  const intended = part.intendedMechanismId === mechanismId;
  const installed = part.location.kind === "installed" && part.location.mechanismId === mechanismId ? part.location : null;
  if (!intended && !installed) return part;
  return {
    ...part,
    ...(intended && (subsystemId ? { intendedSubsystemId: subsystemId } : { intendedMechanismId: null })),
    ...(installed && {
      location: { ...installed, ...(subsystemId ? { subsystemId } : { mechanismId: null }) },
    }),
  };
}
