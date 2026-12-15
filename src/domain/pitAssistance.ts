import { isDeepStrictEqual } from "node:util";
import type { ReadonlyData } from "./types";
import { z } from "zod";

const id = z.string().regex(/^[\w-]{8,100}$/);
const team = z.number().int().min(1).max(99999);
const detail = z.string().trim().min(1).max(400);
const eventAction = z.object({ operationId: id });
const existing = eventAction.extend({ requestId: id, previousId: id });
export const assistanceCommand = z.discriminatedUnion("kind", [
  eventAction.extend({ kind: z.literal("request"), team, need: detail, meetingPoint: detail, neededBy: z.string().trim().max(100) }).strict(),
  existing.extend({ kind: z.literal("offer"), team, supply: detail, pickup: detail }).strict(),
  existing.extend({ kind: z.literal("accept"), offerId: id, replacesOfferId: id.nullable(), note: detail }).strict(),
  existing.extend({ kind: z.literal("withdraw"), offerId: id, note: detail }).strict(),
  existing.extend({ kind: z.enum(["fulfill", "cancel"]), note: detail }).strict(),
]);
const entry = z.object({ command: assistanceCommand, actorId: z.string(), actorName: z.string(), at: z.iso.datetime() }).strict();
export const assistanceRecord = z.object({ id, eventId: z.string(), history: z.array(entry).min(1) }).strict();
export type Assistance = z.infer<typeof assistanceRecord>;
export type AssistanceCommand = z.infer<typeof assistanceCommand>;

export function assistanceState(record: ReadonlyData<Assistance>) {
  const offers = new Map<string, { id: string; team: number; supply: string; pickup: string; actorId: string; actorName: string; withdrawn: boolean }>();
  let acceptedId: string | null = null;
  let status: "open" | "arranged" | "fulfilled" | "cancelled" = "open";
  for (const { command, actorName, actorId } of record.history) {
    switch (command.kind) {
      case "offer":
        offers.set(command.operationId, { id: command.operationId, team: command.team, supply: command.supply, pickup: command.pickup, actorId, actorName, withdrawn: false });
        break;
      case "accept":
        acceptedId = command.offerId;
        status = "arranged";
        break;
      case "withdraw": {
        const offer = offers.get(command.offerId);
        if (offer) offer.withdrawn = true;
        if (acceptedId === command.offerId) { acceptedId = null; status = "open"; }
        break;
      }
      case "fulfill": status = "fulfilled"; break;
      case "cancel": status = "cancelled"; break;
    }
  }
  return { status, acceptedId, offers: [...offers.values()] };
}

export function applyAssistance(records: Assistance[], eventId: string, command: AssistanceCommand, actor: { id: string; name: string }, coordinator: boolean) {
  const conflict = (message: string): never => { throw Object.assign(new Error(message), { statusCode: 409 }); };
  const forbidden = (): never => { throw Object.assign(new Error("The request owner or an event lead must confirm this change."), { statusCode: 403 }); };
  const recordId = command.kind === "request" ? command.operationId : command.requestId;
  const duplicate = records.find(row => row.history.some(entry => entry.command.operationId === command.operationId));
  if (duplicate) {
    const prior = duplicate.history.find(entry => entry.command.operationId === command.operationId)!;
    if (duplicate.eventId === eventId && duplicate.id === recordId && prior.actorId === actor.id && isDeepStrictEqual(prior.command, command)) return duplicate;
    return conflict("This operation already identifies another pit action.");
  }
  const entry = { command, actorId: actor.id, actorName: actor.name, at: new Date().toISOString() };
  if (command.kind === "request") return { id: recordId, eventId, history: [entry] };
  const record = records.find(row => row.eventId === eventId && row.id === recordId);
  if (!record) throw Object.assign(new Error("Pit request not found at this event."), { statusCode: 404 });
  if (record.history.at(-1)?.command.operationId !== command.previousId) return conflict("The pit request changed. Refresh before confirming.");
  const state = assistanceState(record);
  if (state.status === "fulfilled" || state.status === "cancelled") return conflict("This request has closed.");
  const manages = coordinator || record.history[0].actorId === actor.id;
  if (command.kind === "accept" || command.kind === "withdraw") {
    const offer = state.offers.find(row => row.id === command.offerId && !row.withdrawn);
    if (!offer) return conflict("This offer is unavailable.");
    if (command.kind === "accept") {
      if (!manages) return forbidden();
      if (command.replacesOfferId !== state.acceptedId) return conflict("Confirm which accepted offer this change replaces.");
      if (state.acceptedId === offer.id) return conflict("This offer is already accepted.");
    } else if (offer.actorId !== actor.id && !coordinator) {
      throw Object.assign(new Error("The member who recorded this offer or an event lead must withdraw it."), { statusCode: 403 });
    }
  }
  if (command.kind === "fulfill" || command.kind === "cancel") {
    if (!manages) return forbidden();
    if (command.kind === "fulfill" && !state.acceptedId) return conflict("Accept an available offer before recording the handoff.");
  }
  return { ...record, history: [...record.history, entry] };
}
