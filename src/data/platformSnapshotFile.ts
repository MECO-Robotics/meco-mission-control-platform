import { successionRecord } from "../domain/studentSuccession";
import { sponsorRecord } from "../domain/sponsorAgreement";
import { revisionRecord } from "../domain/revisionDisposition";
import { grantRecord } from "../domain/grantApplications";
import { releaseEntry } from "../domain/fabricationRelease";
import { evidenceRow, packetRow } from "../domain/outreachEvidence";
import { appointmentRecord } from "../domain/shopAppointment";
import { configurationRecord } from "../domain/robotConfiguration";
import { reviewRecord } from "../domain/observationReview";
import { selectionRecord } from "../domain/allianceSelection";
import { faultRecord } from "../domain/robotFault";
import { linearStockRecord } from "../domain/linearStock";
import { interviewRecord } from "../domain/pitInterview";
import { physicalCountRecord } from "../domain/physicalCount";
import { packRecord } from "../domain/batteryFleet";
import { briefRecord } from "../domain/matchBrief";
import { coverageRecord } from "../domain/scoutCoverage";
import { scoutingFormRecord } from "../domain/scoutingForm";
import { scoutingSheetRecord } from "../domain/scoutingSheet";
import { pitLoanRecord } from "../domain/pitLoans";
import { spareRecord } from "../domain/eventSpares";
import { turnaroundRecord } from "../domain/matchTurnaround";
import { packingRecord } from "../domain/packingManifest";
import { pairingRecord, qualificationRecord } from "../domain/machineQualification";
import { batchTravelerRecord } from "../domain/batchTraveler";
import { existsSync, linkSync, readFileSync, unlinkSync } from "node:fs";
import { mkdir, rename as renameAsync, writeFile } from "node:fs/promises";
import { dirname } from "node:path";
import { z } from "zod";
import { purchaseItemRecordSchema, purchaseReceiptRecordSchema } from "../routes/purchaseSchemas";
import { hexColorSchema, responsibleGroupIconSchema } from "../routes/routeSchemas";

import { retrospectiveRecord } from "../domain/eventRetrospective";
import { driveReview } from "../domain/driveEvidence";
import { assistanceRecord } from "../domain/pitAssistance";
import { taskRecordTargetsSchema } from "../domain/taskTargets";
import type { PlatformSnapshot } from "../domain/types";
import { artifactSchema, materialSchema, partDefinitionSchema, partInstanceSchema, reportSchema, riskSchema, taskSchema, testResultSchema, subsystemSchema, milestoneSchema, meetingSchema } from "../routes/routeSchemas";

export const PLATFORM_SNAPSHOT_SCHEMA_VERSION = 3 as const;

const snapshotCollectionKeys = [
  "matchBriefs",
  "scoutingForms",
  "observationReviews",
  "fabricationReleases", "revisionChanges", "shopAppointments", "eventSpares", "machineQualifications", "machinePairings", "seasons", "projects", "workTypes", "responsibleGroups", "workstreams", "vendors", "members", "subsystems", "mechanisms",
  "robotConfigurations",
  "materials", "materialTransactions", "pitLoans", "physicalCounts", "artifacts", "partDefinitions", "partInstances", "tasks", "taskSubmissions", "milestones",
  "retrospectiveActions",
  "stockCuts",
  "pitAssistance",
  "milestoneRequirements", "taskDependencies", "qaReports", "qaRequests",
  "driveEvidenceReviews",
  "testResults", "qaFindings", "testFindings", "teamReports", "designIterations", "risks", "workLogs", "workLogSubmissions", "meetings",
  "sponsorAgreements",
  "grantApplications",
  "outreachEvidence", "awardPackets",
  "scoutCoverage", "scoutingSheets", "batteryPacks", "matchTurnarounds", "packingManifests", "attendanceRecords", "events", "manufacturingProcesses", "purchaseItems", "escalations", "actions",
  "studentHandoffs",
  "robotFaults",
  "pitInterviews",
  "allianceSelections",
] as const satisfies readonly (keyof PlatformSnapshot)[];
type UnvalidatedSnapshotKeys = Exclude<keyof PlatformSnapshot, (typeof snapshotCollectionKeys)[number] | "snapshotSchemaVersion" | "qaReviewSequence">;
type AssertNever<T extends never> = T;
type _AssertAllSnapshotCollectionsAreListed = AssertNever<UnvalidatedSnapshotKeys>;

const optionalSnapshotCollectionKeys = new Set<keyof PlatformSnapshot>([
  "sponsorAgreements",
  "retrospectiveActions",
  "driveEvidenceReviews",
  "grantApplications",
  "matchBriefs",
  "scoutingForms",
  "outreachEvidence", "awardPackets",
  "fabricationReleases", "revisionChanges", "shopAppointments", "scoutCoverage", "scoutingSheets", "batteryPacks", "eventSpares", "machineQualifications", "machinePairings", "pitLoans", "physicalCounts", "matchTurnarounds", "packingManifests", "milestoneRequirements", "qaRequests", "actions", "workLogSubmissions", "taskSubmissions",
  "robotConfigurations",
  "observationReviews",
  "allianceSelections",
  "robotFaults",
  "stockCuts",
  "studentHandoffs",
  "pitAssistance",
  "pitInterviews",
]);
const rowSchemas: Partial<Record<keyof PlatformSnapshot, z.ZodType>> = {
  grantApplications: grantRecord,
  outreachEvidence: evidenceRow,
  sponsorAgreements: sponsorRecord,
  awardPackets: packetRow,
  studentHandoffs: successionRecord,
  batteryPacks: packRecord,
  revisionChanges: revisionRecord,
  fabricationReleases: releaseEntry,
  shopAppointments: appointmentRecord,
  robotFaults: faultRecord,
  eventSpares: spareRecord,
  allianceSelections: selectionRecord,
  scoutCoverage: coverageRecord,
  observationReviews: reviewRecord,
  pitInterviews: interviewRecord,
  matchBriefs: briefRecord,
  scoutingSheets: scoutingSheetRecord,
  pitAssistance: assistanceRecord,
  scoutingForms: scoutingFormRecord,
  matchTurnarounds: turnaroundRecord,
  retrospectiveActions: retrospectiveRecord,
  driveEvidenceReviews: driveReview,
  robotConfigurations: configurationRecord,
  physicalCounts: physicalCountRecord,
  packingManifests: packingRecord,
  pitLoans: pitLoanRecord,
  stockCuts: linearStockRecord,
  taskSubmissions: z.object({
    id: z.string().regex(/^[a-f0-9]{64}$/), payloadHash: z.string().regex(/^[a-f0-9]{64}$/), taskId: z.string().min(1),
  }).strict(),
  workLogSubmissions: z.object({ id: z.string().min(1), actorId: z.string().min(1), payloadHash: z.string().regex(/^[a-f0-9]{64}$/) }).strict(),
  machineQualifications: qualificationRecord, machinePairings: pairingRecord,
  members: z.object({
    id: z.string(), name: z.string(), email: z.string(), photoUrl: z.string().optional(),
    role: z.enum(["student", "lead", "mentor", "admin", "external", "unknown"]), elevated: z.boolean(), seasonId: z.string(),
    activeSeasonIds: z.array(z.string()).optional(), plannedWeeklyAttendanceHours: z.number().optional(),
    plannedAttendanceDays: z.array(z.enum(["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"])).optional(),
    plannedAttendanceNotes: z.string().optional(),
  }).strict(),
  projects: z.object({ id: z.string(), teamId: z.string(), seasonId: z.string(), name: z.enum(["Robot", "Media", "Outreach", "Operations", "Strategy", "Training"]), projectType: z.enum(["robot", "media", "outreach", "operations", "strategy", "training"]), description: z.string(), status: z.enum(["planned", "active", "paused", "complete"]) }).strict(),
  responsibleGroups: z.object({ id: z.string(), seasonId: z.string(), name: z.string(), icon: responsibleGroupIconSchema, color: hexColorSchema, projectIds: z.array(z.string()), workTypeIds: z.array(z.string()).default([]), memberIds: z.array(z.string()), primaryMemberIds: z.array(z.string()).default([]), isArchived: z.boolean() }).strict(),
  tasks: taskSchema.passthrough().extend({ id: z.string(), batchTraveler: batchTravelerRecord.optional() }),
  subsystems: subsystemSchema.extend({ id: z.string(), isCore: z.boolean() }).strict(),
  milestones: milestoneSchema.extend({ id: z.string(), seasonId: z.string().optional() }).strict(),
  meetings: meetingSchema.extend({ id: z.string(), rsvpsYes: z.number(), rsvpsMaybe: z.number(), openSignIns: z.number() }).strict(),
  artifacts: artifactSchema.extend({ id: z.string() }).strict(),
  materials: materialSchema.extend({ id: z.string() }).strict(),
  materialTransactions: z.object({ id: z.string(), operationId: z.string(), materialId: z.string(), movementType: z.enum(["opening-balance", "receipt", "consumption", "adjustment", "physical-count"]), countedQuantity: z.number().finite().nonnegative().optional(), quantityDelta: z.number().finite().refine((value) => value !== 0).nullable(), reason: z.string(), recordedAt: z.string(), actorMemberId: z.string().nullable(), taskId: z.string().optional(), projectId: z.string().optional(), purchaseItemId: z.string().optional(), purchaseReceiptId: z.string().optional(), occurredAt: z.string().date().nullable().optional(), sourceReference: z.string().optional() }).strict(),
  partDefinitions: partDefinitionSchema.extend({ id: z.string() }).strict(),
  partInstances: partInstanceSchema.extend({ id: z.string() }).strict(),
  purchaseItems: purchaseItemRecordSchema.extend({ id: z.string(), receipts: z.array(purchaseReceiptRecordSchema).optional() }).strict(),
  risks: riskSchema.extend({ id: z.string(), createdAt: z.string(), updatedAt: z.string(), resolvedAt: z.string().nullable() }).strict(),
  qaReports: reportSchema.options[0].extend({ id: z.string() }).strict(),
  teamReports: reportSchema.options[1].extend({ id: z.string() }).strict(),
  testResults: testResultSchema.extend({ id: z.string(), projectId: z.string(), targetRefs: z.array(z.object({ kind: z.string(), id: z.string() })), verificationOrder: z.number().int().positive().optional() }).strict(),
  qaFindings: z.object({ id: z.string(), reportId: z.string().nullable(), targetRefs: z.array(z.object({ kind: z.string(), id: z.string() })), projectId: z.string(), title: z.string(), detail: z.string(), severity: z.enum(["critical", "high", "medium", "low"]), status: z.enum(["open", "in-progress", "resolved"]), createdAt: z.string(), updatedAt: z.string(), correctiveTaskId: z.string().nullable().optional(), riskId: z.string().nullable().optional(), retests: z.array(z.object({ operationId: z.string().optional(), sourceType: z.enum(["qa", "test"]).optional(), result: z.enum(["pass", "fail"]), notes: z.string(), evidenceNotes: z.string().optional(), observedAt: z.string().optional(), reviewedAt: z.string(), reviewedById: z.string(), order: z.number().int().positive(), verificationOrder: z.number().int().positive().optional(), targetRevisions: z.record(z.string(), z.string()).optional(), inspectedPartInstanceIds: z.array(z.string()).optional(), supersedesId: z.string().optional() })).optional() }).strict(),
  testFindings: z.object({ id: z.string(), reportId: z.string().nullable(), testResultId: z.string(), targetRefs: z.array(z.object({ kind: z.string(), id: z.string() })), projectId: z.string(), title: z.string(), detail: z.string(), severity: z.enum(["critical", "high", "medium", "low"]), status: z.enum(["open", "in-progress", "resolved"]), createdAt: z.string(), updatedAt: z.string(), correctiveTaskId: z.string().nullable().optional(), riskId: z.string().nullable().optional(), retests: z.array(z.object({ operationId: z.string().optional(), sourceType: z.enum(["qa", "test"]).optional(), result: z.enum(["pass", "fail"]), notes: z.string(), evidenceNotes: z.string().optional(), observedAt: z.string().optional(), reviewedAt: z.string(), reviewedById: z.string(), order: z.number().int().positive(), verificationOrder: z.number().int().positive().optional(), targetRevisions: z.record(z.string(), z.string()).optional(), inspectedPartInstanceIds: z.array(z.string()).optional(), supersedesId: z.string().optional() })).optional() }).strict(),
  designIterations: z.object({ id: z.string(), sourceType: z.enum(["qa", "test"]), findingId: z.string(), projectId: z.string(), targetRefs: z.array(z.object({ kind: z.string(), id: z.string() })), notes: z.string(), status: z.enum(["planned", "in-progress", "complete"]), createdAt: z.string(), updatedAt: z.string() }).strict(),
};

export class IncompatibleSnapshotError extends Error {
  constructor(readonly reportedVersion: unknown, message: string, options?: ErrorOptions) {
    super(message, options);
    this.name = "IncompatibleSnapshotError";
  }
}

function looksLikePlatformSnapshot(value: unknown): value is PlatformSnapshot {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return false;
  const snapshot = value as Partial<Record<keyof PlatformSnapshot, unknown>>;
  const collectionsValid = snapshot.snapshotSchemaVersion === PLATFORM_SNAPSHOT_SCHEMA_VERSION && snapshotCollectionKeys.every((key) => {
    const collection = snapshot[key];
    if (optionalSnapshotCollectionKeys.has(key) && collection === undefined) return true;
    if (!Array.isArray(collection)) return false;
    const schema = rowSchemas[key];
    return collection.every((record) => typeof record === "object" && record !== null && !Array.isArray(record) && typeof (record as { id?: unknown }).id === "string" && (!schema || schema.safeParse(record).success));
  });
  if (!collectionsValid) return false;
  const projectNames = { robot: "Robot", media: "Media", outreach: "Outreach", operations: "Operations", strategy: "Strategy", training: "Training" } as const;
  const projects = snapshot.projects as PlatformSnapshot["projects"];
  const projectKeys = new Set<string>();
  for (const project of projects) {
    if (project.name !== projectNames[project.projectType]) return false;
    const key = `${project.seasonId}:${project.projectType}`;
    if (projectKeys.has(key)) return false;
    projectKeys.add(key);
  }
  const seasons = snapshot.seasons as PlatformSnapshot["seasons"];
  const materialIds = new Set((snapshot.materials as PlatformSnapshot["materials"]).map((material) => material.id));
  const taskIds = new Set((snapshot.tasks as PlatformSnapshot["tasks"]).map((task) => task.id));
  const memberIds = new Set((snapshot.members as PlatformSnapshot["members"]).map((member) => member.id));
  const projectIds = new Set((snapshot.projects as PlatformSnapshot["projects"]).map((project) => project.id));
  const purchaseItems = snapshot.purchaseItems as PlatformSnapshot["purchaseItems"];
  const transactionRefsValid = (snapshot.materialTransactions as PlatformSnapshot["materialTransactions"]).every((transaction) =>
    materialIds.has(transaction.materialId) &&
    (transaction.movementType === "physical-count" ? transaction.countedQuantity !== undefined && transaction.quantityDelta === null : transaction.countedQuantity === undefined) &&
    (!transaction.taskId || taskIds.has(transaction.taskId)) &&
    (!transaction.projectId || projectIds.has(transaction.projectId)) &&
    (!transaction.actorMemberId || memberIds.has(transaction.actorMemberId)) &&
    (!transaction.purchaseItemId || purchaseItems.some((item) => item.id === transaction.purchaseItemId)) &&
    (!transaction.purchaseReceiptId || purchaseItems.some((item) => item.receipts?.some((receipt) => receipt.id === transaction.purchaseReceiptId))));
  const counts = (snapshot.physicalCounts ?? []) as NonNullable<PlatformSnapshot["physicalCounts"]>;
  const countRefsValid = counts.every(row => row.id === row.observation.operationId && materialIds.has(row.materialId) &&
    memberIds.has(row.counterId) && (!row.approval || memberIds.has(row.approval.reviewerId)));
  return countRefsValid && transactionRefsValid && (snapshot.qaReviewSequence === undefined || (Number.isInteger(snapshot.qaReviewSequence) && Number(snapshot.qaReviewSequence) >= 0)) && seasons.every((season) => [...projectKeys].some((key) => key.startsWith(`${season.id}:`)));
}

export function loadPlatformSnapshotFile(path: string): PlatformSnapshot | null {
  if (!existsSync(path)) return null;

  let parsed: unknown;
  try {
    parsed = JSON.parse(readFileSync(path, "utf8")) as unknown;
  } catch (error) {
    throw new IncompatibleSnapshotError("unknown", `Platform snapshot at ${path} is not valid JSON.`, { cause: error });
  }

  const version = typeof parsed === "object" && parsed !== null && !Array.isArray(parsed)
    ? (parsed as Record<string, unknown>).snapshotSchemaVersion
    : undefined;
  if (version !== PLATFORM_SNAPSHOT_SCHEMA_VERSION) {
    throw new IncompatibleSnapshotError(version ?? "missing/unknown", `Platform snapshot schema ${String(version ?? "missing/unknown")} is incompatible with supported schema ${PLATFORM_SNAPSHOT_SCHEMA_VERSION}.`);
  }
  if (!looksLikePlatformSnapshot(parsed)) {
    throw new IncompatibleSnapshotError(version, `Platform snapshot at ${path} does not match schema ${PLATFORM_SNAPSHOT_SCHEMA_VERSION}.`);
  }
  if (!parsed.tasks.every((task) => taskRecordTargetsSchema.safeParse(task).success)) {
    throw new IncompatibleSnapshotError(version, `Platform snapshot at ${path} contains unsupported Task targets.`);
  }
  return parsed;
}

function archivePath(path: string, suffix: string) {
  const timestamp = new Date().toISOString().replaceAll(":", "-");
  const base = `${path}.${suffix}-${timestamp}`;
  let candidate = `${base}.json`;
  let index = 1;
  while (existsSync(candidate)) candidate = `${base}-${index++}.json`;
  return candidate;
}

export function archivePlatformSnapshotFile(path: string, suffix = "reset") {
  if (!existsSync(path)) return null;
  const archive = archivePath(path, suffix);
  linkSync(path, archive);
  unlinkSync(path);
  return archive;
}

export function assertSnapshotTaskTargets(snapshot: Pick<PlatformSnapshot, "tasks">) {
  if (!snapshot.tasks.every((task) => taskRecordTargetsSchema.safeParse(task).success)) {
    throw new Error("Unsupported task targets in platform snapshot. Stop the app and run npm run snapshot:reset to archive it and bootstrap canonical development state.");
  }
}

export async function savePlatformSnapshotFile(path: string, snapshot: PlatformSnapshot) {
  await mkdir(dirname(path), { recursive: true });
  const temporaryPath = `${path}.${process.pid}.tmp`;
  await writeFile(temporaryPath, `${JSON.stringify(snapshot)}\n`, {
    encoding: "utf8",
    mode: 0o600,
  });
  await renameAsync(temporaryPath, path);
}
