import { applySuccession, type SuccessionCommand } from "../domain/studentSuccession";
import { applySponsorCommand, sponsorDesk } from "../domain/sponsorAgreement";
import { grantDesk, recordGrantCommand } from "../domain/grantApplications";
import { drawingBasis, fabricationLots, releaseEntry, type FabricationCommand, type ReleaseEntry } from "../domain/fabricationRelease";
import { outreachRegister, revisedEvidence, freezePacket } from "../domain/outreachEvidence";
import { appointmentPairing, sharesShopResource, type Appointment, type ShopCommand } from "../domain/shopAppointment";
import type { Configuration, ConfigurationRequest, FittedPart } from "../domain/robotConfiguration";
import { applyReview, type ReviewCommand } from "../domain/observationReview";
import { applySelection, type SelectionCommand } from "../domain/allianceSelection";
import { faultState, type RobotFault, type FaultCommand } from "../domain/robotFault";
import { availablePieces, planCuts, supportsLinearStock, type CutCommand, type CutList, type CutRecord } from "../domain/linearStock";
import { applyAssistance, type AssistanceCommand } from "../domain/pitAssistance";
import { applyInterview, type InterviewCommand } from "../domain/pitInterview";
import type { CountObservation, PhysicalCount } from "../domain/physicalCount";
import { recordPackCommand, type BatteryCommand } from "../domain/batteryFleet";
import { applyBrief, type BriefCommand } from "../domain/matchBrief";
import { changeCoverage, type CoverageChange } from "../domain/scoutCoverage";
import { applyPublication, formScope, type Publication } from "../domain/scoutingForm";
import { sheetId, importScoutEntries, type ScoutImport } from "../domain/scoutingSheet";
import type { PitLoan, IssueEquipment, ReceiveEquipment } from "../domain/pitLoans";
import { applyTurnaround, isRobotCompetition, turnaroundCrew, type Turnaround } from "../domain/matchTurnaround";
import { captureRevision, dispositionState, type DispositionCommand } from "../domain/revisionDisposition";
import { isDeepStrictEqual } from "node:util";
import { heldSpares, remainingSpare, type SpareCommand } from "../domain/eventSpares";
import { isPackingMilestone, preservesPackedItems, type PackingManifest } from "../domain/packingManifest";
import { assessPairing, qualificationFor, type Qualification, type Pairing } from "../domain/machineQualification";
import { applyTravelerCommand, travelerBalances } from "../domain/batchTraveler";
import { MAX_MANUAL_MOVEMENT_QUANTITY, planManualMovement, planPurchasedStock, restoreMaterialBalances, type ManualMaterialMovement } from "../domain/materialLedger";
import { MAX_RECEIPT_QUANTITY, validateDiscretePurchaseQuantity, validateReceivedPurchaseItemUpdate } from "../domain/purchaseInvariants";
import { isActiveInSeason } from "../domain/seasonMembership";
import { normalizeTaskAssigneeIds, normalizeTaskTargetIds } from "../domain/taskTargets";
import { validateTaskLinks, validateTaskPeople } from "../domain/taskLinks";
import { DEFAULT_PROJECT_TEAM_ID } from "../domain/types";
import { toSlug, uniqueId, uniqueIds } from "../domain/ids";
import { getTaskWaitingOnDependencyRecords, isTaskWaitingOnDependencies } from "../domain/taskDependencyState";
import { derivePartInstanceReadiness } from "../domain/readiness";
import { partInstanceSubsystemId, partInstanceMechanismId } from "../domain/partInstanceLocation";
import { applyRetrospective, type RetroCommand } from "../domain/eventRetrospective";
import { applyDriveEvidence, type DriveCommand } from "../domain/driveEvidence";
import { createHash, randomUUID } from "node:crypto";
import { AsyncLocalStorage } from "node:async_hooks";
import { resolve } from "node:path";

import { createTutorialSnapshot } from "./tutorialSnapshot";
import type { ResponsibleGroupInput } from "./storeTypes";
import type { ReadonlyData, SnapshotView } from "../domain/types";
import type {
  AuditAction,
  AuditActionOperation,
  Artifact,
  DesignIteration,
  Discipline,
  DomainReference,
  MilestoneRequirement,
  Milestone,
  Material,
  MaterialTransaction,
  Mechanism,
  ManufacturingProcessRecord,
  Member,
  PartDefinition,
  PartInstance,
  PlatformSnapshot,
  Project,
  ResponsibleGroup,
  PurchaseItem,
  PurchaseReceipt,
  Report,
  Risk,
  QaReport,
  QaRequest,
  QaFinding,
  Season,
  Subsystem,
  Task,
  TeamReport,
  TaskDependency,
  TestResult,
  TestFinding,
  Workstream,
  WorkLog,
} from "../domain/types";
import { evaluateTaskCompletion } from "../domain/workflows";
import {
  isManualPmCadImportSource,
  markPmCadEditedAfterImport,
  normalizePmCadProvenance,
} from "../domain/pmCadProvenance";
import {
  normalizeMeetingSchedule,
  assertCalendarInterval,
} from "./store/meetingSchedule";
import {
  buildFindings,
  buildReports,
  reportFindingFromFinding,
  reportFromQaReport,
  type FindingListItem,
} from "./store/reportDerivations";
import { assertSnapshotTaskTargets, loadPlatformSnapshotFile, savePlatformSnapshotFile } from "./platformSnapshotFile";
import type {
  ArtifactInput,
  MilestoneInput,
  MaterialInput,
  MeetingInput,
  MechanismInput,
  MemberInput,
  PartDefinitionInput,
  PartInstanceInput,
  ProjectInput,
  QaReportInput,
  QaRequestInput,
  ReportFindingInput,
  ReportInput,
  RiskInput,
  PurchaseItemInput,
  SeasonInput,
  SubsystemInput,
  TaskDependencyInput,
  TaskInput,
  TestResultInput,
  WorkLogInput,
  WorkstreamInput,
} from "./storeTypes";

export type {
  ArtifactInput,
  MilestoneInput,
  MaterialInput,
  MeetingInput,
  MechanismInput,
  MemberInput,
  PartDefinitionInput,
  PartInstanceInput,
  ProjectInput,
  QaReportInput,
  QaRequestInput,
  ReportFindingInput,
  ReportInput,
  RiskInput,
  PurchaseItemInput,
  SeasonInput,
  SubsystemInput,
  TaskDependencyInput,
  TaskInput,
  TestResultInput,
  WorkLogInput,
  WorkstreamInput,
} from "./storeTypes";

export interface MilestoneMatch {
  milestoneId: string;
  matchedRequirementIds: string[];
  isExplicitScheduleRef: boolean;
}

export interface TaskMilestoneMatch {
  taskId: string;
  matchedRequirementIds: string[];
  isExplicitScheduleRef: boolean;
}

export interface AuditMutationContext {
  actorMemberId?: string | null;
  requestId?: string | null;
}

const REDACTED_AUDIT_VALUE = "[redacted]";
const SENSITIVE_AUDIT_FIELD_PATTERN =
  /(password|passcode|secret|token|credential|authorization|authHeader|cookie|session|privateKey|apiKey)/i;

function parseIterationCondition(conditionValue: string) {
  const normalized = conditionValue.trim().toLowerCase();
  const match = normalized.match(/^iteration\s*(?:([<>]=?|==|=)\s*)?(\d+)$/);
  if (!match) {
    return null;
  }

  const [, rawOperator, iterationText] = match;
  const parsedIteration = Number.parseInt(iterationText, 10);
  if (!Number.isFinite(parsedIteration)) {
    return null;
  }

  return {
    operator: rawOperator === "==" || rawOperator === "=" || rawOperator === undefined ? "=" : rawOperator,
    iteration: Math.max(1, Math.trunc(parsedIteration)),
  };
}

function normalizeStateValue(value: string) {
  return value.trim().toUpperCase().replace(/[^A-Z0-9_]/g, "_");
}

function extractComparableState(targetRef: MilestoneRequirement["targetRefs"][number]) {
  if (targetRef.kind === "artifact") {
    const artifact = currentSnapshot.artifacts.find((candidate) => candidate.id === targetRef.id);
    if (!artifact) {
      return null;
    }

    return normalizeStateValue(artifact.status);
  }

  if (targetRef.kind === "part-instance") {
    const partInstance = currentSnapshot.partInstances.find(
      (candidate) => candidate.id === targetRef.id,
    );
    if (!partInstance) {
      return null;
    }

    return normalizeStateValue(derivePartInstanceReadiness(partInstance, currentSnapshot));
  }

  return null;
}

function extractComparableIteration(targetRef: MilestoneRequirement["targetRefs"][number]) {
  if (targetRef.kind === "subsystem") {
    const subsystem = currentSnapshot.subsystems.find((candidate) => candidate.id === targetRef.id);
    return subsystem?.iteration;
  }

  if (targetRef.kind === "mechanism") {
    const mechanism = currentSnapshot.mechanisms.find((candidate) => candidate.id === targetRef.id);
    return mechanism?.iteration;
  }

  return undefined;
}

function isConditionSatisfied({
  targetRef,
  conditionType,
  conditionValue,
}: { targetRef: MilestoneRequirement["targetRefs"][number] } & Pick<MilestoneRequirement, "conditionType" | "conditionValue">) {
  if (conditionType === "custom") {
    return conditionValue.trim().toLowerCase() === "in_scope";
  }

  if (conditionType === "iteration") {
    const parsed = parseIterationCondition(conditionValue);
    if (!parsed) {
      return false;
    }

    const actualIteration = extractComparableIteration(targetRef);
    if (typeof actualIteration !== "number") {
      return false;
    }

    if (parsed.operator === "=") {
      return actualIteration === parsed.iteration;
    }
    if (parsed.operator === ">=") {
      return actualIteration >= parsed.iteration;
    }
    if (parsed.operator === ">") {
      return actualIteration > parsed.iteration;
    }
    if (parsed.operator === "<=") {
      return actualIteration <= parsed.iteration;
    }
    if (parsed.operator === "<") {
      return actualIteration < parsed.iteration;
    }

    return false;
  }

  const parsedState = normalizeStateValue(conditionValue.replace(/^state\s*=\s*/i, ""));
  if (!parsedState.length || parsedState === "STATE") {
    return false;
  }

  const actualState = extractComparableState(targetRef);
  if (!actualState) {
    return false;
  }

  const stateAliases: Record<string, string[]> = {
    COMPLETE: ["COMPLETE", "DONE", "PASS", "PASSED", "OK", "PUBLISHED", "INSTALLED"],
    IN_REVIEW: ["IN_REVIEW", "REVIEW", "UNDER_REVIEW", "REVIEWING"],
    QA_PASSED: ["QA_PASSED", "PASSED", "APPROVED", "COMPLETE", "PUBLISHED"],
  };

  return (
    actualState === parsedState ||
    (stateAliases[parsedState] ?? []).includes(actualState)
  );
}

function matchesMilestoneRequirement({
  milestoneRequirement,
  targetType,
  targetId,
}: {
  milestoneRequirement: ReadonlyData<MilestoneRequirement>;
  targetType: string;
  targetId: string;
}) {
  const targetRef = milestoneRequirement.targetRefs.find((ref) => ref.kind === targetType && ref.id === targetId);
  if (!targetRef) {
    return false;
  }

  if (milestoneRequirement.conditionType === "custom") {
    return true;
  }

  return isConditionSatisfied({ targetRef, conditionType: milestoneRequirement.conditionType, conditionValue: milestoneRequirement.conditionValue });
}

function normalizeMemberSeasonMembership(
  member: Member,
  fallbackSeasonId: string,
): Member {
  const seasonId = member.seasonId || fallbackSeasonId;
  const activeSeasonIds = uniqueIds([...(member.activeSeasonIds ?? []), seasonId]);
  return {
    ...member,
    seasonId,
    activeSeasonIds: activeSeasonIds.length > 0 ? activeSeasonIds : [seasonId],
    plannedWeeklyAttendanceHours: normalizePlannedWeeklyAttendanceHours(
      member.plannedWeeklyAttendanceHours,
    ),
    plannedAttendanceDays: normalizePlannedAttendanceDays(member.plannedAttendanceDays),
    plannedAttendanceNotes:
      typeof member.plannedAttendanceNotes === "string"
        ? member.plannedAttendanceNotes.trim()
        : "",
  };
}

const PLANNED_ATTENDANCE_DAYS = new Set([
  "monday",
  "tuesday",
  "wednesday",
  "thursday",
  "friday",
  "saturday",
  "sunday",
] as const);

function normalizePlannedWeeklyAttendanceHours(value: number | undefined) {
  if (!Number.isFinite(value) || value === undefined || value <= 0) {
    return 0;
  }

  return Number(value.toFixed(2));
}

function normalizePlannedAttendanceDays(days: Member["plannedAttendanceDays"] | undefined) {
  return uniqueIds(days ?? []).filter((day): day is NonNullable<Member["plannedAttendanceDays"]>[number] =>
    PLANNED_ATTENDANCE_DAYS.has(day as NonNullable<Member["plannedAttendanceDays"]>[number]),
  );
}

function normalizePartDefinitionSeasonMembership(
  partDefinition: PartDefinition,
  fallbackSeasonId: string,
): PartDefinition {
  const seasonId = partDefinition.seasonId || fallbackSeasonId;
  const activeSeasonIds = uniqueIds([...(partDefinition.activeSeasonIds ?? []), seasonId]);
  return {
    ...partDefinition,
    seasonId,
    activeSeasonIds: activeSeasonIds.length > 0 ? activeSeasonIds : [seasonId],
  };
}

function normalizeSubsystemSerialAlias(value: string | undefined) {
  if (typeof value !== "string") {
    return undefined;
  }

  const normalized = value.trim().toUpperCase().replace(/[^A-Z0-9]/g, "");
  return normalized.length > 0 ? normalized.slice(0, 8) : undefined;
}

function deriveSubsystemSerialAlias(name: string) {
  const trimmedName = typeof name === "string" ? name.trim() : "";
  if (!trimmedName) {
    return "SYS";
  }

  const words = trimmedName
    .split(/[^A-Za-z0-9]+/)
    .map((word) => word.trim())
    .filter(Boolean);
  const initials = words.map((word) => word[0] ?? "").join("").toUpperCase();
  if (initials.length >= 2) {
    return initials.slice(0, 8);
  }

  const lettersOnly = trimmedName.replace(/[^A-Za-z0-9]/g, "").toUpperCase();
  return (lettersOnly.slice(0, 2) || "SY").slice(0, 8);
}

function normalizeTaskCreatedAt(task: Task) {
  if (typeof task.createdAt === "string" && task.createdAt.trim()) {
    return task.createdAt;
  }

  const candidateDate = task.startDate || task.dueDate;
  if (typeof candidateDate === "string" && /^\d{4}-\d{2}-\d{2}$/.test(candidateDate)) {
    return new Date(`${candidateDate}T00:00:00.000Z`).toISOString();
  }

  return new Date().toISOString();
}

function formatTaskSerial(task: Task, subsystem: Subsystem | undefined) {
  const serialNumber = typeof task.serialNumber === "number" ? task.serialNumber : 0;
  const alias = subsystem?.serialAlias ?? deriveSubsystemSerialAlias(subsystem?.name ?? "");
  return `T-${alias}${serialNumber}`;
}

function normalizeSnapshotTaskSerials(snapshot: PlatformSnapshot): PlatformSnapshot {
  const normalizedSubsystems = snapshot.subsystems.map((subsystem) => ({
    ...subsystem,
    serialAlias: normalizeSubsystemSerialAlias(subsystem.serialAlias),
  }));
  const subsystemsById = new Map(
    normalizedSubsystems.map((subsystem) => [subsystem.id, subsystem] as const),
  );

  const tasksWithCreatedAt = snapshot.tasks.map((task) => ({
    ...task,
    createdAt: normalizeTaskCreatedAt(task),
  }));

  const tasksBySubsystemId = new Map<string, Task[]>();
  for (const task of tasksWithCreatedAt) {
    const bucket = tasksBySubsystemId.get(task.subsystemIds[0] ?? "");
    if (bucket) {
      bucket.push(task);
    } else {
      tasksBySubsystemId.set(task.subsystemIds[0] ?? "", [task]);
    }
  }

  const normalizedTasks = tasksWithCreatedAt.map((task) => task);
  const taskIndexById = new Map(normalizedTasks.map((task, index) => [task.id, index] as const));

  for (const [subsystemId, tasks] of tasksBySubsystemId) {
    const subsystem = subsystemsById.get(subsystemId);
    const usedNumbers = new Set<number>();
    let maxSerialNumber = 0;
    const missingSerialTasks: Task[] = [];

    for (const task of tasks) {
      if (typeof task.serialNumber !== "number" || !Number.isFinite(task.serialNumber)) {
        missingSerialTasks.push(task);
        continue;
      }

      const serialNumber = Math.trunc(task.serialNumber);
      if (serialNumber < 1 || usedNumbers.has(serialNumber)) {
        missingSerialTasks.push({ ...task, serialNumber: undefined });
        continue;
      }

      usedNumbers.add(serialNumber);
      maxSerialNumber = Math.max(maxSerialNumber, serialNumber);
    }

    const nextMissingSerialTasks = missingSerialTasks
      .map((task) => ({
        ...task,
        createdAt: normalizeTaskCreatedAt(task),
      }))
      .sort((a, b) => {
        const diff = a.createdAt!.localeCompare(b.createdAt!);
        return diff !== 0 ? diff : a.id.localeCompare(b.id);
      });

    let nextSerialNumber = maxSerialNumber;
    for (const task of nextMissingSerialTasks) {
      nextSerialNumber += 1;
      usedNumbers.add(nextSerialNumber);

      const index = taskIndexById.get(task.id);
      if (index === undefined) {
        continue;
      }

      normalizedTasks[index] = {
        ...normalizedTasks[index],
        createdAt: task.createdAt,
        serialNumber: nextSerialNumber,
      };
    }

    for (const task of tasks) {
      const index = taskIndexById.get(task.id);
      if (index === undefined) {
        continue;
      }

      const updated = normalizedTasks[index];
      const serialNumber = typeof updated.serialNumber === "number" ? updated.serialNumber : 0;
      normalizedTasks[index] = {
        ...updated,
        serialNumber,
        serial: formatTaskSerial({ ...updated, serialNumber }, subsystem),
      };
    }
  }

  return {
    ...snapshot,
    subsystems: normalizedSubsystems,
    tasks: normalizedTasks,
  };
}

function deriveTaskSummaries(snapshot: PlatformSnapshot): PlatformSnapshot {
  const hours = new Map<string, number>();
  for (const log of snapshot.workLogs) {
    if (log.recordType === "reconstructed" || log.hours === null) continue;
    hours.set(log.taskId, (hours.get(log.taskId) ?? 0) + log.hours);
  }
  const blockedTaskIds = new Set(snapshot.risks.filter((risk) => risk.blocksWork && risk.status !== "resolved")
    .flatMap((risk) => risk.relatedTargets.filter((target) => target.kind === "task").map((target) => target.id)));
  return { ...snapshot, tasks: snapshot.tasks.map((task) => ({
    ...task, actualHours: hours.get(task.id) ?? 0, checklistItems: task.checklistItems ?? [], isBlocked: blockedTaskIds.has(task.id),
  })) };
}

function canonicalizeSnapshot(snapshot: SnapshotView): PlatformSnapshot {
  const clonedSnapshot = structuredClone(snapshot) as PlatformSnapshot;
  assertSnapshotTaskTargets(clonedSnapshot);
  const fallbackSeasonId = clonedSnapshot.seasons[0]?.id ?? "default-season";
  const normalizedProjects = clonedSnapshot.projects.map((project) => ({
    ...project,
    teamId: normalizeProjectTeamId(project.teamId),
  }));
  const projectsById = new Map(normalizedProjects.map((project) => [project.id, project] as const));

  const normalizeMilestoneSeasonId = (milestone: Milestone) => {
    if (milestone.seasonId) {
      return milestone.seasonId;
    }

    const projectSeasonId =
      (milestone.projectIds ?? [])
        .map((projectId) => projectsById.get(projectId)?.seasonId ?? null)
        .find((seasonId): seasonId is string => Boolean(seasonId)) ?? null;

    return projectSeasonId ?? fallbackSeasonId;
  };

  const normalizedMilestones = clonedSnapshot.milestones.map((milestone) => {
    return {
      ...milestone,
      seasonId: normalizeMilestoneSeasonId(milestone),
      status: milestone.status ?? "planned",
      photoUrl: typeof milestone.photoUrl === "string" ? milestone.photoUrl : "",
    };
  });

  const normalizedSnapshot = normalizePartInstanceSnapshot({
    ...clonedSnapshot,
    projects: normalizedProjects,
    subsystems: clonedSnapshot.subsystems.map((subsystem) => ({
      ...subsystem,
      ...normalizePmCadProvenance(subsystem),
    })),
    members: clonedSnapshot.members.map((member) =>
      normalizeMemberSeasonMembership(member, fallbackSeasonId),
    ),
    mechanisms: clonedSnapshot.mechanisms.map((mechanism) => ({
      ...mechanism,
      ...normalizePmCadProvenance(mechanism),
    })),
    partDefinitions: clonedSnapshot.partDefinitions.map((partDefinition) =>
      normalizePartDefinitionSeasonMembership(
        {
          ...partDefinition,
          ...normalizePmCadProvenance(partDefinition),
        },
        fallbackSeasonId,
      ),
    ),
    partInstances: clonedSnapshot.partInstances.map((partInstance) => ({
      ...partInstance,
      ...normalizePmCadProvenance(partInstance),
    })),
    milestones: normalizedMilestones,
    milestoneRequirements: clonedSnapshot.milestoneRequirements,
    qaRequests: clonedSnapshot.qaRequests ?? [],
    workLogSubmissions: clonedSnapshot.workLogSubmissions ?? clonedSnapshot.workLogs.flatMap((log) =>
      log.submissionId && log.createdById ? [{ id: log.submissionId, actorId: log.createdById, payloadHash: workLogPayloadHash(log) }] : []),
    workLogs: clonedSnapshot.workLogs.map((workLog) => ({
      ...workLog,
      createdById: workLog.createdById ?? null,
    })),
    purchaseItems: clonedSnapshot.purchaseItems.map((item) => ({
      ...item,
      approvedById: item.approvedById ?? null,
      approvedAt: item.approvedAt ?? null,
      deliveredAt: item.deliveredAt ?? null,
      receipts: item.receipts ?? [],
    })),
    meetings: clonedSnapshot.meetings.map((meeting) =>
      normalizeMeetingSchedule(meeting, fallbackSeasonId),
    ),
  });

  const materialTransactions = clonedSnapshot.materialTransactions ?? [];
  return deriveTaskSummaries(normalizeSnapshotTaskSerials({
    ...normalizedSnapshot,
    materialTransactions,
    materials: restoreMaterialBalances(normalizedSnapshot.materials, materialTransactions),
    actions: normalizedSnapshot.actions ?? [],
  }));
}

function ownSnapshot(snapshot: PlatformSnapshot, previous?: PlatformSnapshot): PlatformSnapshot {
  // Only reuse roots from our deeply frozen publication. New input, even when
  // externally frozen, must still be detached and validated before publication.
  const changes = { ...snapshot };
  if (previous) {
    for (const key of Object.keys(changes) as (keyof PlatformSnapshot)[]) {
      if (changes[key] === previous[key]) delete changes[key];
    }
  }
  const owned = structuredClone(changes);
  const ancestors = new WeakSet<object>();
  const freeze = (value: unknown): void => {
    if (value === null || value === undefined || typeof value === "string" || typeof value === "boolean") {
      return;
    }
    if (typeof value === "number" && Number.isFinite(value)) {
      return;
    }
    if (typeof value !== "object" ||
      (!Array.isArray(value) && Object.getPrototypeOf(value) !== Object.prototype)) {
      throw new TypeError("Platform snapshots require plain JSON data.");
    }
    if (ancestors.has(value)) {
      throw new TypeError("Platform snapshots cannot contain cyclic data.");
    }
    if (Object.isFrozen(value)) {
      return;
    }
    ancestors.add(value);
    Object.freeze(value);
    for (const child of Object.values(value)) {
      freeze(child);
    }
    ancestors.delete(value);
  };
  freeze(owned);
  return Object.freeze({ ...snapshot, ...owned });
}

interface SnapshotState {
  current: PlatformSnapshot;
  interactive: PlatformSnapshot | null;
  mutation?: {
    userKey?: string;
    destination: "global" | "tutorial" | "end-tutorial";
    dirty: boolean;
  };
}

interface SnapshotOwner {
  path: string;
  durable: boolean;
  global: SnapshotState;
  tutorials: Map<string, SnapshotState>;
  context: AsyncLocalStorage<SnapshotState>;
  tails: Map<string | symbol, Promise<void>>;
}
const ownerContext = new AsyncLocalStorage<SnapshotOwner>();
const globalMutationKey = Symbol("global snapshot");
let defaultOwner: SnapshotOwner | undefined;
const durableOwners = new Map<string, SnapshotOwner>();

export interface PlatformStoreOptions {
  durability?: "durable" | "memory";
  snapshotPath?: string;
}

function newSnapshotOwner(options: PlatformStoreOptions = {}): SnapshotOwner {
  const path = resolve(process.cwd(), options.snapshotPath ?? process.env.PLATFORM_SNAPSHOT_PATH ?? "data/platform-snapshot.json");
  const durable = options.durability !== "memory";
  const existing = durable ? durableOwners.get(path) : undefined;
  if (existing) return existing;
  const owner: SnapshotOwner = {
    path,
    durable,
    global: { current: ownSnapshot(canonicalizeSnapshot(durable ? loadPlatformSnapshotFile(path) ?? createTutorialSnapshot() : createTutorialSnapshot())), interactive: null },
    tutorials: new Map(),
    context: new AsyncLocalStorage<SnapshotState>(),
    tails: new Map(),
  };
  if (durable) durableOwners.set(path, owner);
  return owner;
}
function activeOwner() {
  return ownerContext.getStore() ?? (defaultOwner ??= newSnapshotOwner({ durability: "memory" }));
}

export interface PlatformStore {
  run<T>(operation: () => T): T;
}

export function createPlatformStore(options: PlatformStoreOptions = {}): PlatformStore {
  const owner = newSnapshotOwner(options);
  return { run: (operation) => ownerContext.run(owner, operation) };
}

function activeSnapshotState() {
  return activeOwner().context.getStore() ?? activeOwner().global;
}

const currentSnapshot = new Proxy({} as PlatformSnapshot, {
  get: (_target, property) => Reflect.get(activeSnapshotState().current, property),
  set: () => false,
  defineProperty: () => false,
  deleteProperty: () => false,
  ownKeys: () => Reflect.ownKeys(activeSnapshotState().current),
  getOwnPropertyDescriptor: (_target, property) => {
    const descriptor = Reflect.getOwnPropertyDescriptor(activeSnapshotState().current, property);
    return descriptor ? { ...descriptor, configurable: true } : undefined;
  },
});

function replaceCurrentSnapshot(snapshot: PlatformSnapshot) {
  const state = activeSnapshotState();
  if (state === activeOwner().global && activeOwner().durable) {
    throw new Error("Durable platform mutations require a request transaction.");
  }
  const previous = state.current;
  assertCompletedTaskDependenciesDoNotBecomeUnresolved(previous, snapshot);
  const summariesUnchanged = snapshot.tasks === previous.tasks && snapshot.workLogs === previous.workLogs && snapshot.risks === previous.risks;
  state.current = ownSnapshot(summariesUnchanged ? snapshot : deriveTaskSummaries(snapshot), previous);
  if (state.mutation) {
    state.mutation.dirty = true;
  }
}

function assertCompletedTaskDependenciesDoNotBecomeUnresolved(previous: SnapshotView, next: SnapshotView) {
  const previousTasks = new Map(previous.tasks.map((task) => [task.id, task]));
  for (const task of next.tasks) {
    if (task.status !== "complete" || previousTasks.get(task.id)?.status !== "complete") continue;
    const previouslyWaiting = new Set(getTaskWaitingOnDependencyRecords(task.id, previous).map((dependency) => dependency.id));
    const newlyWaiting = getTaskWaitingOnDependencyRecords(task.id, next).find((dependency) => !previouslyWaiting.has(dependency.id));
    if (newlyWaiting) {
      throw Object.assign(new Error("A completed task cannot become blocked by a dependency."), { statusCode: 409 });
    }
  }
}

async function acquireSnapshotLock(key: string | symbol) {
  const owner = activeOwner();
  let releaseLock!: () => void;
  const previous = owner.tails.get(key) ?? Promise.resolve();
  const tail = new Promise<void>((resolve) => {
    releaseLock = resolve;
  });
  owner.tails.set(key, tail);
  await previous;
  return () => {
    if (owner.tails.get(key) === tail) {
      owner.tails.delete(key);
    }
    releaseLock();
  };
}

export async function acquireSnapshotMutation(userKey?: string) {
  const owner = activeOwner();
  // Resolve the destination after the user queue, so a preceding reset/end wins.
  const releaseUser = userKey ? await acquireSnapshotLock(userKey) : undefined;
  const tutorial = userKey ? owner.tutorials.get(userKey) : undefined;
  const releaseGlobal = tutorial ? undefined : await acquireSnapshotLock(globalMutationKey);
  const source = tutorial ?? owner.global;
  const mutation: NonNullable<SnapshotState["mutation"]> = {
    userKey,
    destination: tutorial ? "tutorial" : "global",
    dirty: false,
  };
  const state: SnapshotState = {
    current: source.current,
    interactive: source.interactive,
    mutation,
  };
  let released = false;

  return {
    enter() {
      owner.context.enterWith(state);
    },
    hasChanges() {
      return mutation.dirty;
    },
    async commit() {
      if (released) {
        throw new Error("Cannot commit a released snapshot mutation.");
      }
      if (!mutation.dirty) {
        return;
      }
      try {
        if (mutation.destination === "global") {
          if (owner.durable) {
            await savePlatformSnapshotFile(owner.path, state.current);
          }
          owner.global.current = state.current;
          owner.global.interactive = state.interactive;
        } else if (userKey) {
          if (mutation.destination === "end-tutorial") {
            owner.tutorials.delete(userKey);
          } else {
            owner.tutorials.set(userKey, {
              current: state.current,
              interactive: state.interactive,
            });
          }
        }
      } finally {
        mutation.dirty = false;
      }
    },
    release() {
      if (!released) {
        released = true;
        owner.context.enterWith(userKey
          ? owner.tutorials.get(userKey) ?? owner.global
          : owner.global);
        releaseGlobal?.();
        releaseUser?.();
      }
    },
  };
}

function getInteractiveTutorialSnapshot() {
  return activeSnapshotState().interactive;
}

function setInteractiveTutorialSnapshot(snapshot: PlatformSnapshot | null) {
  activeSnapshotState().interactive = snapshot;
}

function tutorialStateForMutation(userKey: string) {
  const state = activeSnapshotState();
  return state.mutation?.userKey === userKey
    ? state.mutation.destination === "tutorial" ? state : undefined
    : activeOwner().tutorials.get(userKey);
}

export function runWithInteractiveTutorialSession<T>(userKey: string, run: () => T): T {
  return activeOwner().context.run(activeOwner().tutorials.get(userKey) ?? activeOwner().global, run);
}

function normalizeProjectTeamId(teamId: string | null | undefined) {
  const normalized = teamId?.trim();
  return normalized ? normalized : DEFAULT_PROJECT_TEAM_ID;
}

function getDefaultProjectTeamId(snapshot: Pick<PlatformSnapshot, "projects">) {
  const firstTeamId = snapshot.projects.find((project) => project.teamId?.trim())?.teamId;
  return normalizeProjectTeamId(firstTeamId);
}

function isElevatedMemberRole(role: Member["role"]): boolean {
  return role === "lead" || role === "admin";
}

function normalizeIteration(iteration: number | undefined) {
  return Number.isFinite(iteration) && iteration && iteration >= 1
    ? Math.trunc(iteration)
    : 1;
}

function normalizeWorkspaceColor(color: string | undefined) {
  if (typeof color !== "string") {
    return undefined;
  }

  const trimmedColor = color.trim();
  return /^#[0-9A-Fa-f]{6}$/.test(trimmedColor) ? trimmedColor : undefined;
}

function normalizePartInstanceSnapshot(snapshot: PlatformSnapshot) {
  return {
    ...snapshot,
    partInstances: snapshot.partInstances.map((partInstance) => ({
      ...partInstance,
      photoUrl: typeof partInstance.photoUrl === "string" ? partInstance.photoUrl : "",
    })),
  };
}

function escapeRegExp(value: string) {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function getNextPartNumberForPrefix(prefixInput: string) {
  const prefix = prefixInput.trim().toUpperCase();
  if (!prefix) {
    return "P-001";
  }

  const pattern = new RegExp(`^${escapeRegExp(prefix)}-(\\d+)$`, "i");
  let maxSerial = 0;
  for (const partDefinition of currentSnapshot.partDefinitions) {
    const match = pattern.exec(partDefinition.partNumber.trim());
    if (!match) {
      continue;
    }

    const parsed = Number(match[1]);
    if (!Number.isFinite(parsed)) {
      continue;
    }

    maxSerial = Math.max(maxSerial, parsed);
  }

  const nextSerial = maxSerial + 1;
  return `${prefix}-${String(nextSerial).padStart(3, "0")}`;
}

function resolvePartNumberForNewPartDefinition(
  requestedPartNumber: string | undefined,
  isHardware: boolean,
) {
  const trimmed = (requestedPartNumber ?? "").trim();
  if (!trimmed) {
    return getNextPartNumberForPrefix(isHardware ? "H" : "P");
  }

  const normalized = trimmed.toUpperCase();
  const prefixMatch = /^([A-Z0-9]{2,10})-?$/.exec(normalized);
  const hasDigits = /\d/.test(normalized);
  if (prefixMatch && !hasDigits) {
    return getNextPartNumberForPrefix(prefixMatch[1]);
  }

  return trimmed;
}

function normalizeTaskTargets(task: Task): Task {
  return {
    ...task,
    workstreamIds: uniqueIds(task.workstreamIds),
    subsystemIds: uniqueIds(task.subsystemIds),
    mechanismIds: uniqueIds(task.mechanismIds),
    partInstanceIds: uniqueIds(task.partInstanceIds),
    assigneeIds: normalizeTaskAssigneeIds(task.assigneeIds, task.ownerId),
  };
}

export type { FindingListItem } from "./store/reportDerivations";

export type TaskTargetType =
  | "project"
  | "workstream"
  | "subsystem"
  | "mechanism"
  | "part-instance"
  | "artifact"
  | "milestone";

export interface TaskTargetLink {
  id: string;
  taskId: string;
  taskTitle: string;
  projectId: string;
  workstreamId: string | null;
  subsystemId: string;
  targetType: TaskTargetType;
  targetId: string;
}

function flattenTaskTargets(task: Task): TaskTargetLink[] {
  const links: TaskTargetLink[] = [];
  const appendTargets = (targetType: TaskTargetType, targetIds: string[]) => {
    for (const targetId of targetIds) {
      links.push({
        id: `${task.id}:${targetType}:${targetId}`,
        taskId: task.id,
        taskTitle: task.title,
        projectId: task.projectId,
        workstreamId: task.workstreamIds[0] ?? null,
        subsystemId: task.subsystemIds[0] ?? "",
        targetType,
        targetId,
      });
    }
  };

  appendTargets("project", [task.projectId]);
  appendTargets("workstream", uniqueIds(task.workstreamIds));
  appendTargets("subsystem", uniqueIds(task.subsystemIds));
  appendTargets("mechanism", uniqueIds(task.mechanismIds));
  appendTargets("part-instance", uniqueIds(task.partInstanceIds));
  appendTargets("milestone", task.scheduleRefs.filter((ref) => ref.kind === "milestone").map(({ id }) => id));

  return links;
}

const DEFAULT_SEASON_PROJECTS: Array<{
  key: string;
  name: Project["name"];
  projectType: Project["projectType"];
}> = [
  { key: "robot", name: "Robot", projectType: "robot" },
  { key: "media", name: "Media", projectType: "media" },
  { key: "outreach", name: "Outreach", projectType: "outreach" },
  { key: "operations", name: "Operations", projectType: "operations" },
  { key: "strategy", name: "Strategy", projectType: "strategy" },
  { key: "training", name: "Training", projectType: "training" },
];

const TUTORIAL_SEASON_ID = "default-season";
const TUTORIAL_SEASON_NAME = "Tutorial Season";
const EXPECTED_TUTORIAL_PROJECT_NAMES = [
  "Robot",
  "Media",
  "Outreach",
  "Operations",
  "Strategy",
  "Training",
] as const;

const ROBOT_DEFAULT_MECHANISM_TEMPLATES: Array<{
  key: string;
  name: string;
  description: string;
}> = [
  {
    key: "left-front-module",
    name: "Left Front Module",
    description: "Swerve drive and steering assembly for the front-left corner.",
  },
  {
    key: "right-front-module",
    name: "Right Front Module",
    description: "Swerve drive and steering assembly for the front-right corner.",
  },
  {
    key: "left-back-module",
    name: "Left Back Module",
    description: "Swerve drive and steering assembly for the rear-left corner.",
  },
  {
    key: "right-back-module",
    name: "Right Back Module",
    description: "Swerve drive and steering assembly for the rear-right corner.",
  },
  {
    key: "chassis",
    name: "Chassis",
    description: "Primary frame rails and structural mounting interfaces.",
  },
];

function buildRobotProjectDefaults(
  projectId: string,
  subsystemIds: Set<string>,
  mechanismIds: Set<string>,
) {
  const subsystemId =
    uniqueId(toSlug(`${projectId}-drivetrain`) || "drivetrain", subsystemIds);
  subsystemIds.add(subsystemId);

  const subsystem: Subsystem = {
    id: subsystemId,
    projectId,
    name: "Drivetrain",
    description:
      "Core drivetrain with four swerve modules and chassis integration.",
    iteration: 1,
    isArchived: false,
    isCore: true,
    parentSubsystemId: null,
    responsibleEngineerId: null,
    mentorIds: [],
  };

  const mechanisms: Mechanism[] = ROBOT_DEFAULT_MECHANISM_TEMPLATES.map(
    (template) => {
      const mechanismId =
        uniqueId(
          toSlug(`${projectId}-${template.key}`) || template.key,
          mechanismIds,
        );
      mechanismIds.add(mechanismId);

      return {
        id: mechanismId,
        subsystemId,
        name: template.name,
        description: template.description,
        iteration: 1,
        isArchived: false,
      };
    },
  );

  return {
    subsystems: [subsystem],
    mechanisms,
  };
}

function generatedTaskPeople(subsystem: Subsystem, auditContext: AuditMutationContext) {
  const project = findProject(subsystem.projectId);
  if (!project) throw Object.assign(new Error("The selected project does not exist."), { statusCode: 400 });
  const eligible = (id: string | null | undefined, roles: readonly string[]) => {
    const member = currentSnapshot.members.find((member) => member.id === id);
    return member && roles.includes(member.role) && isActiveInSeason(member, project.seasonId) ? member.id : null;
  };
  let ownerId = eligible(subsystem.responsibleEngineerId, ["student", "lead"]);
  let mentorId = subsystem.mentorIds.map((id) => eligible(id, ["mentor"])).find(Boolean) ?? null;
  if (!ownerId && !mentorId) {
    ownerId = eligible(auditContext.actorMemberId, ["student", "lead"]);
    mentorId = eligible(auditContext.actorMemberId, ["mentor"]);
  }
  if (!ownerId && !mentorId) {
    throw Object.assign(new Error("Assign a student/lead engineer or mentor before creating an automatically generated task."), { statusCode: 400 });
  }
  return { ownerId, mentorId, assigneeIds: uniqueIds([ownerId]) };
}

function createMechanismWiringTask(mechanism: Mechanism, auditContext: AuditMutationContext): Task {
  const subsystem = currentSnapshot.subsystems.find(
    (candidate) => candidate.id === mechanism.subsystemId,
  );
  if (!subsystem) throw Object.assign(new Error("The selected subsystem does not exist."), { statusCode: 400 });

  const task: Task = {
    id: randomUUID(),
    createdAt: new Date().toISOString(),
    projectId: subsystem.projectId,
    workTypeId: requireGeneratedTaskWorkTypeId(subsystem.projectId, "electrical-wiring"),
    responsibleGroupId: null,
    requestedById: null,
    scheduleRefs: [],
    manufacturingDetails: null,
    workstreamIds: [],
    title: `Wire ${mechanism.name}`,
    summary: `Complete wiring and harness verification for ${mechanism.name}.`,
    subsystemIds: [subsystem.id],
    mechanismIds: [mechanism.id],
    partInstanceIds: [],
    ...generatedTaskPeople(subsystem, auditContext),
    startDate: new Date().toISOString().slice(0, 10),
    dueDate: new Date().toISOString().slice(0, 10),
    priority: "medium",
    status: "not-started",
    estimatedHours: 4,
    actualHours: 0,
    checklistItems: [],

    requiresDocumentation: true,
  };

  return task;
}

function requireGeneratedTaskWorkTypeId(projectId: string, code: string) {
  const project = findProject(projectId);
  const requestedId = project ? `${project.projectType}:${code}` : "";
  const workType = currentSnapshot.workTypes.find((workType) => workType.id === requestedId && workType.code === code && workType.projectType === project?.projectType && workType.isActive);
  if (!workType) throw Object.assign(new Error(`Automatically generated tasks require an active ${code} work type in the selected project.`), { statusCode: 400 });
  return workType.id;
}

function createSubsystemIntegrationTask(subsystem: Subsystem, auditContext: AuditMutationContext): Task | null {
  if (!subsystem.parentSubsystemId) {
    return null;
  }

  const parentSubsystem = currentSnapshot.subsystems.find(
    (candidate) => candidate.id === subsystem.parentSubsystemId,
  );
  if (!parentSubsystem || parentSubsystem.projectId !== subsystem.projectId) {
    throw Object.assign(new Error("The selected parent subsystem must exist in the selected project."), { statusCode: 400 });
  }

  const task: Task = {
    id: randomUUID(),
    createdAt: new Date().toISOString(),
    projectId: parentSubsystem.projectId,
    workTypeId: requireGeneratedTaskWorkTypeId(parentSubsystem.projectId, "testing"),
    responsibleGroupId: null,
    requestedById: null,
    scheduleRefs: [],
    manufacturingDetails: null,
    workstreamIds: [],
    title: `Integrate ${subsystem.name}`,
    summary: `Complete integration and interface verification for ${subsystem.name}.`,
    subsystemIds: [parentSubsystem.id],
    mechanismIds: [],
    partInstanceIds: [],
    ...generatedTaskPeople(parentSubsystem, auditContext),
    startDate: new Date().toISOString().slice(0, 10),
    dueDate: new Date().toISOString().slice(0, 10),
    priority: "medium",
    status: "not-started",
    estimatedHours: 4,
    actualHours: 0,
    checklistItems: [],

    requiresDocumentation: true,
  };

  return task;
}

function nextWorkLogId() {
  const highestSequence = currentSnapshot.workLogs.reduce((max, workLog) => {
    const match = /^log-(\d+)$/.exec(workLog.id);
    if (!match) {
      return max;
    }

    return Math.max(max, Number(match[1]));
  }, 0);

  return `log-${highestSequence + 1}`;
}

function nextActionIds(count: number) {
  const highestSequence = (currentSnapshot.actions ?? []).reduce((max, action) => {
    const match = /^action-(\d+)$/.exec(action.id);
    if (!match) {
      return max;
    }

    return Math.max(max, Number(match[1]));
  }, 0);

  return Array.from({ length: count }, (_, index) => `action-${highestSequence + index + 1}`);
}

function resolveEntityLabel(value: string | null | undefined, fallbackId: string) {
  const trimmed = typeof value === "string" ? value.trim() : "";
  return trimmed.length > 0 ? trimmed : fallbackId;
}

function formatEntityTypeLabel(entityType: string) {
  const normalized = entityType.replace(/[_-]+/g, " ").trim();
  if (!normalized) {
    return "record";
  }

  return normalized;
}

function buildActionMessage(args: {
  operation: AuditActionOperation;
  entityType: string;
  entityLabel: string;
  changedFields: string[];
}) {
  const verb =
    args.operation === "create"
      ? "Created"
      : args.operation === "update"
        ? "Updated"
        : "Deleted";
  const entityTypeLabel = formatEntityTypeLabel(args.entityType);

  if (args.operation === "update" && args.changedFields.length > 0) {
    return `${verb} ${entityTypeLabel} ${args.entityLabel} (${args.changedFields.join(", ")})`;
  }

  return `${verb} ${entityTypeLabel} ${args.entityLabel}`;
}

function collectChangedFields(previous: object, next: object) {
  const previousRecord = previous as Record<string, unknown>;
  const nextRecord = next as Record<string, unknown>;
  const keys = new Set<string>([...Object.keys(previousRecord), ...Object.keys(nextRecord)]);
  return Array.from(keys)
    .filter((key) => {
      const previousValue = previousRecord[key];
      const nextValue = nextRecord[key];

      if (typeof previousValue === "function" || typeof nextValue === "function") {
        return false;
      }

      return JSON.stringify(previousValue) !== JSON.stringify(nextValue);
    })
    .sort((left, right) => left.localeCompare(right));
}

function collectProvidedFields(input: Record<string, unknown>) {
  return Object.entries(input)
    .filter(([, value]) => value !== undefined)
    .map(([key]) => key)
    .sort((left, right) => left.localeCompare(right));
}

function isSensitiveAuditField(fieldName: string) {
  return SENSITIVE_AUDIT_FIELD_PATTERN.test(fieldName);
}

function summarizeAuditValue(fieldName: string, value: unknown): unknown {
  if (isSensitiveAuditField(fieldName)) {
    return REDACTED_AUDIT_VALUE;
  }

  if (value === null || value === undefined) {
    return value ?? null;
  }

  if (typeof value === "string") {
    return value.length > 120 ? `${value.slice(0, 117)}...` : value;
  }

  if (typeof value === "number" || typeof value === "boolean") {
    return value;
  }

  if (Array.isArray(value)) {
    return {
      type: "array",
      count: value.length,
      values: value
        .slice(0, 10)
        .map((item) => summarizeAuditValue(fieldName, item)),
    };
  }

  if (typeof value === "object") {
    return {
      type: "object",
      keys: Object.keys(value as Record<string, unknown>).sort((left, right) =>
        left.localeCompare(right),
      ),
    };
  }

  return String(value);
}

function buildAuditSummary(
  record: object,
  changedFields: string[],
) {
  const auditRecord = record as Record<string, unknown>;
  return Object.fromEntries(
    changedFields.map((fieldName) => [
      fieldName,
      summarizeAuditValue(fieldName, auditRecord[fieldName]),
    ]),
  );
}

function buildAuditAction(args: {
  operation: AuditActionOperation;
  entityType: string;
  entityId: string;
  entityLabel?: string | null;
  changedFields?: string[];
  beforeJson?: object;
  afterJson?: object;
  projectId?: string | null;
  projectIds?: Array<string | null | undefined>;
  taskId?: string | null;
  subsystemId?: string | null;
  actorMemberId?: string | null;
  requestId?: string | null;
  memberIds?: Array<string | null | undefined>;
  detailsJson?: Record<string, unknown>;
}, id = nextActionIds(1)[0]) {
  const entityLabel = resolveEntityLabel(args.entityLabel, args.entityId);
  const changedFields = uniqueIds(args.changedFields ?? []).sort((left, right) =>
    left.localeCompare(right),
  );
  const projectIds = uniqueIds([...(args.projectIds ?? []), args.projectId]);
  const action: AuditAction = {
    id,
    timestamp: new Date().toISOString(),
    operation: args.operation,
    entityType: args.entityType,
    entityId: args.entityId,
    entityLabel,
    message: buildActionMessage({
      operation: args.operation,
      entityType: args.entityType,
      entityLabel,
      changedFields,
    }),
    changedFields,
    ...(args.beforeJson ? { beforeJson: buildAuditSummary(args.beforeJson, changedFields) } : {}),
    ...(args.afterJson ? { afterJson: buildAuditSummary(args.afterJson, changedFields) } : {}),
    ...(args.detailsJson ? { detailsJson: args.detailsJson } : {}),
    requestId: args.requestId ?? null,
    projectId: projectIds[0] ?? null,
    ...(projectIds.length > 0 ? { projectIds } : {}),
    taskId: args.taskId ?? null,
    subsystemId: args.subsystemId ?? null,
    actorMemberId: args.actorMemberId ?? null,
    memberIds: uniqueIds(args.memberIds ?? []),
  };

  return action;
}

function publishAuditedSnapshot(snapshot: PlatformSnapshot, ...args: Parameters<typeof buildAuditAction>[0][]) {
  const ids = nextActionIds(args.length);
  const actions = args.map((audit, index) => buildAuditAction(audit, ids[index]));
  replaceCurrentSnapshot({ ...snapshot, actions: [...(snapshot.actions ?? []), ...actions] });
}

export function recordAuditAction(args: Parameters<typeof buildAuditAction>[0]) {
  publishAuditedSnapshot(activeSnapshotState().current, args);
}

export function getSnapshot(): SnapshotView {
  return activeSnapshotState().current;
}

export interface TutorialBaselineState {
  seasonId: string | null;
  seasonName: string | null;
  expectedProjectNames: string[];
  projectIdsByName: Record<string, string>;
  missingProjectNames: string[];
}

function buildTutorialBaselineState(snapshot: PlatformSnapshot): TutorialBaselineState {
  const tutorialSeason =
    snapshot.seasons.find((season) => season.id === TUTORIAL_SEASON_ID) ??
    snapshot.seasons.find((season) => season.name === TUTORIAL_SEASON_NAME) ??
    null;
  const tutorialSeasonId = tutorialSeason?.id ?? null;
  const tutorialSeasonName = tutorialSeason?.name ?? null;
  const seasonProjects =
    tutorialSeasonId === null
      ? []
      : snapshot.projects.filter((project) => project.seasonId === tutorialSeasonId);
  const projectIdsByName: Record<string, string> = {};

  for (const expectedProjectName of EXPECTED_TUTORIAL_PROJECT_NAMES) {
    const project = seasonProjects.find(
      (candidate) => candidate.name === expectedProjectName,
    );

    if (project) {
      projectIdsByName[expectedProjectName] = project.id;
    }
  }

  const missingProjectNames = EXPECTED_TUTORIAL_PROJECT_NAMES.filter(
    (name) => projectIdsByName[name] === undefined,
  );

  return {
    seasonId: tutorialSeasonId,
    seasonName: tutorialSeasonName,
    expectedProjectNames: [...EXPECTED_TUTORIAL_PROJECT_NAMES],
    projectIdsByName,
    missingProjectNames,
  };
}

export function getTutorialBaselineState() {
  return buildTutorialBaselineState(currentSnapshot);
}

export function resetStore(snapshot?: SnapshotView) {
  if (activeOwner().durable) {
    return;
  }

  activeOwner().global.current = ownSnapshot(canonicalizeSnapshot(snapshot ?? createTutorialSnapshot()));
  activeOwner().global.interactive = null;
  activeOwner().tutorials.clear();
}

export function resetTutorialBaseline(userKey?: string) {
  if (userKey) {
    const state = tutorialStateForMutation(userKey);
    if (!state) {
      return buildTutorialBaselineState(createTutorialSnapshot());
    }

    state.current = ownSnapshot(canonicalizeSnapshot(createTutorialSnapshot()));
    if (state.mutation) {
      state.mutation.dirty = true;
    }
    return buildTutorialBaselineState(state.current);
  }

  const tutorialSnapshot = getInteractiveTutorialSnapshot();
  replaceCurrentSnapshot(canonicalizeSnapshot(createTutorialSnapshot()));
  setInteractiveTutorialSnapshot(tutorialSnapshot);
  return getTutorialBaselineState();
}

export function startInteractiveTutorialSession(userKey?: string) {
  if (userKey) {
    const current = ownSnapshot(canonicalizeSnapshot(createTutorialSnapshot()));
    const state = activeSnapshotState();
    if (state.mutation?.userKey === userKey) {
      state.current = current;
      state.interactive = current;
      state.mutation.destination = "tutorial";
      state.mutation.dirty = true;
    } else {
      activeOwner().tutorials.set(userKey, { current, interactive: current });
    }
    return;
  }

  setInteractiveTutorialSnapshot(activeSnapshotState().current);
  replaceCurrentSnapshot(canonicalizeSnapshot(createTutorialSnapshot()));
}

export function resetInteractiveTutorialSession(userKey?: string) {
  if (userKey) {
    const state = tutorialStateForMutation(userKey);
    if (!state?.interactive) {
      return false;
    }

    if (state.mutation) {
      state.current = activeOwner().global.current;
      state.interactive = null;
      state.mutation.destination = "end-tutorial";
      state.mutation.dirty = true;
    } else {
      activeOwner().tutorials.delete(userKey);
    }
    return true;
  }

  const tutorialSnapshot = getInteractiveTutorialSnapshot();
  if (!tutorialSnapshot) {
    return false;
  }

  replaceCurrentSnapshot(structuredClone(tutorialSnapshot));
  setInteractiveTutorialSnapshot(null);
  return true;
}

export function getSeasons(): SnapshotView["seasons"] {
  return currentSnapshot.seasons;
}

export function createSeason(input: SeasonInput) {
  const seasonIds = new Set(currentSnapshot.seasons.map((season) => season.id));
  const seasonId = uniqueId(toSlug(input.name) || "season", seasonIds);
  const season: Season = {
    id: seasonId,
    name: input.name,
    type: input.type,
    startDate: input.startDate,
    endDate: input.endDate,
  };

  const projectIds = new Set(currentSnapshot.projects.map((project) => project.id));
  const teamId = getDefaultProjectTeamId(currentSnapshot);
  const projects: Project[] = DEFAULT_SEASON_PROJECTS.map((template) => {
    const projectId = uniqueId(`${seasonId}-${template.key}`, projectIds);
    projectIds.add(projectId);

    return {
      id: projectId,
      teamId,
      seasonId: season.id,
      name: template.name,
      projectType: template.projectType,
      description: `${template.name} scope for ${season.name}.`,
      status: "active",
    };
  });

  const subsystemIds = new Set(currentSnapshot.subsystems.map((subsystem) => subsystem.id));
  const mechanismIds = new Set(currentSnapshot.mechanisms.map((mechanism) => mechanism.id));
  const subsystems: Subsystem[] = [];
  const mechanisms: Mechanism[] = [];

  projects.forEach((project) => {
    if (project.projectType !== "robot") {
      return;
    }

    const defaults = buildRobotProjectDefaults(project.id, subsystemIds, mechanismIds);
    subsystems.push(...defaults.subsystems);
    mechanisms.push(...defaults.mechanisms);
  });

  replaceCurrentSnapshot({
    ...currentSnapshot,
    seasons: [...currentSnapshot.seasons, season],
    projects: [...currentSnapshot.projects, ...projects],
    subsystems: [...currentSnapshot.subsystems, ...subsystems],
    mechanisms: [...currentSnapshot.mechanisms, ...mechanisms],
  });

  recordAuditAction({
    operation: "create",
    entityType: "season",
    entityId: season.id,
    entityLabel: season.name,
  });

  return season;
}

export function getProjects(): SnapshotView["projects"] {
  return currentSnapshot.projects;
}

export function createProject(input: ProjectInput) {
  const projectIds = new Set(currentSnapshot.projects.map((project) => project.id));
  const season = currentSnapshot.seasons.find((candidate) => candidate.id === input.seasonId);
  const teamId = normalizeProjectTeamId(input.teamId ?? getDefaultProjectTeamId(currentSnapshot));
  const project: Project = {
    id: uniqueId(toSlug(`${input.seasonId}-${input.name}`) || "project", projectIds),
    teamId,
    seasonId: input.seasonId,
    name: input.name,
    projectType: input.projectType,
    description: input.description ?? `${input.name} scope${season ? ` for ${season.name}` : ""}.`,
    status: input.status ?? "active",
  };

  const subsystemIds = new Set(currentSnapshot.subsystems.map((subsystem) => subsystem.id));
  const mechanismIds = new Set(currentSnapshot.mechanisms.map((mechanism) => mechanism.id));
  const defaults =
    project.projectType === "robot"
      ? buildRobotProjectDefaults(project.id, subsystemIds, mechanismIds)
      : { subsystems: [] as Subsystem[], mechanisms: [] as Mechanism[] };

  replaceCurrentSnapshot({
    ...currentSnapshot,
    projects: [...currentSnapshot.projects, project],
    subsystems: [...currentSnapshot.subsystems, ...defaults.subsystems],
    mechanisms: [...currentSnapshot.mechanisms, ...defaults.mechanisms],
  });

  recordAuditAction({
    operation: "create",
    entityType: "project",
    entityId: project.id,
    entityLabel: project.name,
    projectId: project.id,
  });

  return project;
}

export function updateProject(
  projectId: string,
  input: Partial<Pick<ProjectInput, "description" | "name" | "status">>,
) {
  const previousProject = currentSnapshot.projects.find((project) => project.id === projectId);
  if (!previousProject) {
    return null;
  }

  const updatedProject: Project = {
    ...previousProject,
    ...input,
  };

  replaceCurrentSnapshot({
    ...currentSnapshot,
    projects: currentSnapshot.projects.map((project) =>
      project.id === projectId ? updatedProject : project,
    ),
  });

  recordAuditAction({
    operation: "update",
    entityType: "project",
    entityId: updatedProject.id,
    entityLabel: updatedProject.name,
    projectId: updatedProject.id,
    changedFields: collectChangedFields(
      previousProject,
      updatedProject,
    ),
  });

  return updatedProject;
}

export function getWorkstreams(): SnapshotView["workstreams"] {
  return currentSnapshot.workstreams;
}

export function createWorkstream(input: WorkstreamInput) {
  const workstreamIds = new Set(
    currentSnapshot.workstreams.map((workstream) => workstream.id),
  );
  const workstream: Workstream = {
    id: uniqueId(toSlug(input.name) || "workstream", workstreamIds),
    projectId: input.projectId,
    name: input.name,
    color: normalizeWorkspaceColor(input.color),
    description: input.description,
    isArchived: input.isArchived ?? false,
  };

  replaceCurrentSnapshot({
    ...currentSnapshot,
    workstreams: [...currentSnapshot.workstreams, workstream],
  });

  recordAuditAction({
    operation: "create",
    entityType: "workstream",
    entityId: workstream.id,
    entityLabel: workstream.name,
    projectId: workstream.projectId,
  });

  return workstream;
}

export function updateWorkstream(workstreamId: string, input: Partial<WorkstreamInput>) {
  const previousWorkstream = currentSnapshot.workstreams.find(
    (workstream) => workstream.id === workstreamId,
  );
  if (!previousWorkstream) {
    return null;
  }
  const nextColor =
    input.color === undefined ? undefined : normalizeWorkspaceColor(input.color);

  const updatedWorkstream: Workstream = {
    ...previousWorkstream,
    ...input,
    color: input.color === undefined ? previousWorkstream.color : nextColor,
  };

  const nextSnapshot = {
    ...currentSnapshot,
    workstreams: currentSnapshot.workstreams.map((workstream) =>
      workstream.id === workstreamId ? updatedWorkstream : workstream,
    ),
  };
  const changedTaskIds = previousWorkstream.projectId === updatedWorkstream.projectId
    ? new Set<string>()
    : new Set(currentSnapshot.tasks.filter((task) => task.workstreamIds.includes(workstreamId)).map((task) => task.id));
  replaceCurrentSnapshot(markTaskCompletionScopeChanged(nextSnapshot, changedTaskIds));

  recordAuditAction({
    operation: "update",
    entityType: "workstream",
    entityId: updatedWorkstream.id,
    entityLabel: updatedWorkstream.name,
    projectId: updatedWorkstream.projectId,
    changedFields: collectChangedFields(
      previousWorkstream,
      updatedWorkstream,
    ),
  });

  return updatedWorkstream;
}

export function getResponsibleGroups(): SnapshotView["responsibleGroups"] {
  return currentSnapshot.responsibleGroups;
}

function normalizeResponsibleGroupPrimaries(
  groups: ResponsibleGroup[],
  preferredGroupId: string,
  preferredMemberIds: string[],
) {
  const membersById = new Map(currentSnapshot.members.map((member) => [member.id, member]));
  const preferred = new Set(preferredMemberIds);
  const primaryBySeasonAndMember = new Map<string, string>();
  for (const member of currentSnapshot.members) {
    if (member.role !== "student" && member.role !== "lead") continue;
    const seasons = new Set(groups.filter((group) => group.memberIds.includes(member.id)).map((group) => group.seasonId));
    for (const seasonId of seasons) {
      const key = `${seasonId}\u0000${member.id}`;
      const eligibleGroups = groups.filter((group) => !group.isArchived && group.seasonId === seasonId && group.memberIds.includes(member.id) && (member.activeSeasonIds ?? [member.seasonId]).includes(seasonId));
      const preferredGroup = preferred.has(member.id) ? eligibleGroups.find((group) => group.id === preferredGroupId) : undefined;
      const existingPrimary = eligibleGroups.find((group) => (group.primaryMemberIds ?? []).includes(member.id));
      const primary = preferredGroup ?? existingPrimary ?? eligibleGroups[0];
      if (primary) primaryBySeasonAndMember.set(key, primary.id);
    }
  }
  return groups.map((group) => ({
    ...group,
    primaryMemberIds: group.memberIds.filter((memberId) => {
      const member = membersById.get(memberId);
      return (member?.role === "student" || member?.role === "lead") && primaryBySeasonAndMember.get(`${group.seasonId}\u0000${memberId}`) === group.id;
    }),
  }));
}

export function createResponsibleGroup(input: ResponsibleGroupInput) {
  const previousGroups = currentSnapshot.responsibleGroups;
  const ids = new Set(currentSnapshot.responsibleGroups.map((group) => group.id));
  const id = uniqueId(toSlug(input.name) || "team", ids);
  const groups = normalizeResponsibleGroupPrimaries([
    ...currentSnapshot.responsibleGroups,
    { ...input, workTypeIds: input.workTypeIds ?? [], projectIds: uniqueIds(input.projectIds), memberIds: uniqueIds(input.memberIds), primaryMemberIds: uniqueIds(input.primaryMemberIds), id, isArchived: input.isArchived ?? false },
  ], id, input.primaryMemberIds);
  const created = groups.find((group) => group.id === id)!;
  replaceCurrentSnapshot({ ...currentSnapshot, responsibleGroups: groups });
  for (const group of groups) {
    const previous = previousGroups.find((candidate) => candidate.id === group.id);
    if (previous && previous.primaryMemberIds.join("\u0000") !== group.primaryMemberIds.join("\u0000")) {
      recordAuditAction({ operation: "update", entityType: "responsible-group", entityId: group.id, entityLabel: group.name, memberIds: group.memberIds, changedFields: ["primaryMemberIds"] });
    }
  }
  recordAuditAction({ operation: "create", entityType: "responsible-group", entityId: created.id, entityLabel: created.name, memberIds: created.memberIds });
  return created;
}

export function updateResponsibleGroup(groupId: string, input: Partial<ResponsibleGroupInput>, auditContext: AuditMutationContext = {}) {
  const previousGroups = currentSnapshot.responsibleGroups;
  const previous = previousGroups.find((group) => group.id === groupId);
  if (!previous) return null;
  const name = input.name ?? previous.name;
  const projectIds = input.projectIds === undefined ? previous.projectIds : uniqueIds(input.projectIds);
  const updated = { ...previous, ...input, name, workTypeIds: input.workTypeIds === undefined ? previous.workTypeIds : uniqueIds(input.workTypeIds), projectIds, memberIds: input.memberIds === undefined ? previous.memberIds : uniqueIds(input.memberIds), primaryMemberIds: input.primaryMemberIds === undefined ? previous.primaryMemberIds : uniqueIds(input.primaryMemberIds) };
  const groups = normalizeResponsibleGroupPrimaries(currentSnapshot.responsibleGroups.map((group) => group.id === groupId ? updated : group), groupId, input.primaryMemberIds ?? []);
  const normalizedUpdated = groups.find((group) => group.id === groupId)!;
  replaceCurrentSnapshot({ ...currentSnapshot, responsibleGroups: groups });
  for (const group of groups) {
    if (group.id === groupId) continue;
    const previousGroup = previousGroups.find((candidate) => candidate.id === group.id);
    if (previousGroup && previousGroup.primaryMemberIds.join("\u0000") !== group.primaryMemberIds.join("\u0000")) {
      recordAuditAction({ operation: "update", entityType: "responsible-group", entityId: group.id, entityLabel: group.name, actorMemberId: auditContext.actorMemberId ?? null, requestId: auditContext.requestId ?? null, memberIds: group.memberIds, changedFields: ["primaryMemberIds"] });
    }
  }
  recordAuditAction({ operation: "update", entityType: "responsible-group", entityId: normalizedUpdated.id, entityLabel: normalizedUpdated.name, actorMemberId: auditContext.actorMemberId ?? null, requestId: auditContext.requestId ?? null, memberIds: normalizedUpdated.memberIds, changedFields: collectChangedFields(previous, normalizedUpdated) });
  return normalizedUpdated;
}

export function removeResponsibleGroup(groupId: string, auditContext: AuditMutationContext = {}) {
  const group = currentSnapshot.responsibleGroups.find((candidate) => candidate.id === groupId);
  if (!group) return null;
  const previousGroups = currentSnapshot.responsibleGroups;
  const unassignedTaskCount = currentSnapshot.tasks.filter((task) => task.responsibleGroupId === groupId).length;
  const remainingGroups = normalizeResponsibleGroupPrimaries(
    currentSnapshot.responsibleGroups.filter((candidate) => candidate.id !== groupId),
    "",
    [],
  );
  replaceCurrentSnapshot({
    ...currentSnapshot,
    responsibleGroups: remainingGroups,
    tasks: currentSnapshot.tasks.map((task) => task.responsibleGroupId === groupId ? { ...task, responsibleGroupId: null } : task),
    artifacts: withoutResponsibleGroupTarget(currentSnapshot.artifacts, groupId),
    milestoneRequirements: currentSnapshot.milestoneRequirements?.map((item) => ({ ...item, targetRefs: withoutResponsibleGroupRef(item.targetRefs, groupId) })),
    qaReports: withoutResponsibleGroupTarget(currentSnapshot.qaReports, groupId),
    teamReports: withoutResponsibleGroupTarget(currentSnapshot.teamReports, groupId),
    qaRequests: currentSnapshot.qaRequests?.map((item) => ({ ...item, targetRefs: withoutResponsibleGroupRef(item.targetRefs, groupId) })),
    testResults: withoutResponsibleGroupTarget(currentSnapshot.testResults, groupId),
    qaFindings: withoutResponsibleGroupTarget(currentSnapshot.qaFindings, groupId),
    testFindings: withoutResponsibleGroupTarget(currentSnapshot.testFindings, groupId),
    designIterations: withoutResponsibleGroupTarget(currentSnapshot.designIterations, groupId),
    risks: currentSnapshot.risks.map((risk) => ({
      ...risk,
      ownerGroupId: risk.ownerGroupId === groupId ? null : risk.ownerGroupId,
      relatedTargets: withoutResponsibleGroupRef(risk.relatedTargets, groupId),
    })),
  });
  for (const remaining of remainingGroups) {
    const previous = previousGroups.find((candidate) => candidate.id === remaining.id);
    if (previous && previous.primaryMemberIds.join("\u0000") !== remaining.primaryMemberIds.join("\u0000")) {
      recordAuditAction({ operation: "update", entityType: "responsible-group", entityId: remaining.id, entityLabel: remaining.name, actorMemberId: auditContext.actorMemberId ?? null, requestId: auditContext.requestId ?? null, memberIds: remaining.memberIds, changedFields: ["primaryMemberIds"] });
    }
  }
  recordAuditAction({
    operation: "delete",
    entityType: "responsible-group",
    entityId: group.id,
    entityLabel: group.name,
    actorMemberId: auditContext.actorMemberId ?? null,
    requestId: auditContext.requestId ?? null,
    projectIds: group.projectIds,
    memberIds: group.memberIds,
    detailsJson: { unassignedTaskCount },
  });
  return group;
}

function withoutResponsibleGroupRef(refs: DomainReference[], groupId: string) {
  return refs.filter((ref) => ref.kind !== "responsible-group" || ref.id !== groupId);
}

function withoutResponsibleGroupTarget<T extends { targetRefs: DomainReference[] }>(records: T[], groupId: string) {
  return records.map((record) => ({ ...record, targetRefs: withoutResponsibleGroupRef(record.targetRefs, groupId) }));
}

export function getMembers(): SnapshotView["members"] {
  return currentSnapshot.members;
}

export function getSubsystems(): SnapshotView["subsystems"] {
  return currentSnapshot.subsystems;
}

export function getMechanisms(): SnapshotView["mechanisms"] {
  return currentSnapshot.mechanisms;
}

export function getMaterials(): SnapshotView["materials"] {
  return currentSnapshot.materials;
}

export function getArtifacts(): SnapshotView["artifacts"] {
  return currentSnapshot.artifacts;
}

export function getPartDefinitions(): SnapshotView["partDefinitions"] {
  return currentSnapshot.partDefinitions;
}

export function getPartInstances(): SnapshotView["partInstances"] {
  return currentSnapshot.partInstances;
}

export function getTasks(): SnapshotView["tasks"] {
  return currentSnapshot.tasks;
}

export function getMilestones(): SnapshotView["milestones"] {
  return currentSnapshot.milestones;
}

export function getMilestoneRequirements(): NonNullable<SnapshotView["milestoneRequirements"]> {
  return currentSnapshot.milestoneRequirements ?? [];
}

export function getTaskDependencies(): SnapshotView["taskDependencies"] {
  return currentSnapshot.taskDependencies;
}

export function getQaReports(): SnapshotView["qaReports"] {
  return currentSnapshot.qaReports;
}

export function getQaRequests(): NonNullable<SnapshotView["qaRequests"]> {
  return currentSnapshot.qaRequests ?? [];
}

export function getTestResults(): SnapshotView["testResults"] {
  return currentSnapshot.testResults;
}

export function getDesignIterations(): SnapshotView["designIterations"] {
  return currentSnapshot.designIterations;
}

export function getReports() {
  return buildReports(currentSnapshot);
}

export function getFindings(): FindingListItem[] {
  return buildFindings(currentSnapshot);
}

export function getTaskTargets() {
  const taskTargets = currentSnapshot.tasks.flatMap((task) => flattenTaskTargets(task));
  const taskById = new Map(currentSnapshot.tasks.map((task) => [task.id, task]));
  const evidenceTargets = currentSnapshot.artifacts.flatMap((artifact) =>
    artifact.targetRefs.flatMap((ref) => {
      if (ref.kind !== "task") return [];
      const task = taskById.get(ref.id);
      if (!task) return [];
      return [{
        id: `${task.id}:artifact:${artifact.id}`,
        taskId: task.id,
        taskTitle: task.title,
        projectId: task.projectId,
        workstreamId: task.workstreamIds[0] ?? null,
        subsystemId: task.subsystemIds[0] ?? "",
        targetType: "artifact" as const,
        targetId: artifact.id,
      }];
    }),
  );
  return [...taskTargets, ...evidenceTargets];
}

function matchTaskTargetsToMilestoneRequirements(
  targets: ReturnType<typeof flattenTaskTargets>,
  requirements: readonly ReadonlyData<MilestoneRequirement>[],
) {
  const matchedRequirementIdsByMilestone = new Map<string, Set<string>>();

  for (const target of targets) {
    for (const requirement of requirements) {
      if (
        !matchesMilestoneRequirement({
          milestoneRequirement: requirement,
          targetType: target.targetType,
          targetId: target.targetId,
        })
      ) {
        continue;
      }

      const matchedRequirementIds =
        matchedRequirementIdsByMilestone.get(requirement.milestoneId) ?? new Set<string>();
      matchedRequirementIds.add(requirement.id);
      matchedRequirementIdsByMilestone.set(requirement.milestoneId, matchedRequirementIds);
    }
  }

  return matchedRequirementIdsByMilestone;
}

export function getMilestonesForTask(taskId: string): MilestoneMatch[] {
  const task = currentSnapshot.tasks.find((candidate) => candidate.id === taskId);
  if (!task) {
    return [];
  }

  const taskTargets = flattenTaskTargets(task);
  const matchedMilestoneIds = matchTaskTargetsToMilestoneRequirements(
    taskTargets,
    getMilestoneRequirements(),
  );
  const explicitScheduleMilestoneIds = new Set(
    taskTargets
      .filter((target) => target.targetType === "milestone")
      .map((target) => target.targetId),
  );

  for (const milestoneId of explicitScheduleMilestoneIds) {
    if (!matchedMilestoneIds.has(milestoneId)) {
      matchedMilestoneIds.set(milestoneId, new Set<string>());
    }
  }

  const milestoneOrder = new Map(
    currentSnapshot.milestones.map((milestone, index) => [milestone.id, index] as const),
  );

  return Array.from(matchedMilestoneIds.entries())
    .sort(([left], [right]) => {
      return (milestoneOrder.get(left) ?? Number.MAX_SAFE_INTEGER) -
        (milestoneOrder.get(right) ?? Number.MAX_SAFE_INTEGER);
    })
    .map(([milestoneId, requirementIds]) => ({
      milestoneId,
      matchedRequirementIds: Array.from(requirementIds),
      isExplicitScheduleRef: explicitScheduleMilestoneIds.has(milestoneId),
    }));
}

export function getTasksForMilestone(milestoneId: string): TaskMilestoneMatch[] {
  const requirements = getMilestoneRequirements().filter(
    (requirement) => requirement.milestoneId === milestoneId,
  );

  return currentSnapshot.tasks
    .map((task) => {
      const taskTargets = flattenTaskTargets(task);
      const matchedRequirementIds =
        matchTaskTargetsToMilestoneRequirements(taskTargets, requirements).get(milestoneId) ??
        new Set<string>();
      const isExplicitScheduleRef = taskTargets.some(
        (target) => target.targetType === "milestone" && target.targetId === milestoneId,
      );

      if (matchedRequirementIds.size > 0 || isExplicitScheduleRef) {
        return {
          taskId: task.id,
          matchedRequirementIds: Array.from(matchedRequirementIds),
          isExplicitScheduleRef,
        };
      }

      return null;
    })
    .filter((match): match is TaskMilestoneMatch => match !== null);
}

export function getRisks(): SnapshotView["risks"] {
  return currentSnapshot.risks;
}

function getSubsystemProjectId(subsystemId: string | null | undefined) {
  return currentSnapshot.subsystems.find((subsystem) => subsystem.id === subsystemId)
    ?.projectId;
}

function getSeasonAuditDetails(...records: Array<{
  seasonId?: string | null;
  activeSeasonIds?: string[];
}>) {
  const seasonIds = uniqueIds(
    records.flatMap((record) => [
      record.seasonId,
      ...(record.activeSeasonIds ?? []),
    ]),
  );
  const latestRecord = records[records.length - 1];
  return {
    ...(typeof latestRecord?.seasonId === "string" ? { seasonId: latestRecord.seasonId } : {}),
    activeSeasonIds: seasonIds,
  };
}

function getRiskProjectIds(risk: Risk) {
  return [risk.projectId];
}

export function createRisk(input: RiskInput) {
  const riskIds = new Set(currentSnapshot.risks.map((risk) => risk.id));
  const risk: Risk = {
    id: uniqueId(toSlug(input.title) || "risk", riskIds),
    ...input,
    ownerMemberId: input.ownerMemberId ?? null,
    createdByMemberId: input.createdByMemberId ?? null,
    mitigationDueDate: input.mitigationDueDate ?? null,
    createdAt: new Date().toISOString(),
    updatedAt: new Date().toISOString(),
    resolvedAt: input.resolvedAt ?? (input.status === "resolved" ? new Date().toISOString() : null),
  };

  replaceCurrentSnapshot({
    ...currentSnapshot,
    risks: [...currentSnapshot.risks, risk],
  });

  recordAuditAction({
    operation: "create",
    entityType: "risk",
    entityId: risk.id,
    entityLabel: risk.title,
    projectIds: getRiskProjectIds(risk),
    taskId: risk.mitigationTaskId,
  });

  return risk;
}

export function updateRisk(riskId: string, input: Partial<Omit<RiskInput, "createdByMemberId">>) {
  const previousRisk = currentSnapshot.risks.find((risk) => risk.id === riskId);
  if (!previousRisk) {
    return null;
  }

  const updatedRisk: Risk = {
    ...previousRisk,
    ...input,
    createdByMemberId: previousRisk.createdByMemberId,
    updatedAt: new Date().toISOString(),
    resolvedAt: input.status === "resolved" ? previousRisk.resolvedAt ?? input.resolvedAt ?? new Date().toISOString() : input.status ? null : previousRisk.resolvedAt,
    mitigationTaskId:
      input.mitigationTaskId === undefined
        ? previousRisk.mitigationTaskId
        : input.mitigationTaskId,
  };

  replaceCurrentSnapshot({
    ...currentSnapshot,
    risks: currentSnapshot.risks.map((risk) =>
      risk.id === riskId ? updatedRisk : risk,
    ),
  });

  const projectIds = uniqueIds([
    ...getRiskProjectIds(previousRisk),
    ...getRiskProjectIds(updatedRisk),
  ]);
  recordAuditAction({
    operation: "update",
    entityType: "risk",
    entityId: updatedRisk.id,
    entityLabel: updatedRisk.title,
    projectIds,
    taskId: updatedRisk.mitigationTaskId,
    changedFields: collectChangedFields(
      previousRisk,
      updatedRisk,
    ),
  });

  return updatedRisk;
}

export function removeRisk(riskId: string) {
  const risk = currentSnapshot.risks.find((candidate) => candidate.id === riskId);
  if (!risk) {
    return null;
  }
  assertRisksHaveNoCorrectiveFindingLinks(new Set([riskId]));
  const projectIds = getRiskProjectIds(risk);

  replaceCurrentSnapshot({
    ...currentSnapshot,
    risks: currentSnapshot.risks.filter((candidate) => candidate.id !== riskId),
  });

  recordAuditAction({
    operation: "delete",
    entityType: "risk",
    entityId: risk.id,
    entityLabel: risk.title,
    projectIds,
    taskId: risk.mitigationTaskId,
    detailsJson: {
      source: risk.source,
      relatedTargets: risk.relatedTargets,
      projectIds,
    },
  });

  return risk;
}

export function getPurchaseItems(): SnapshotView["purchaseItems"] {
  return currentSnapshot.purchaseItems;
}

export function createManufacturingProcess(input: Pick<ManufacturingProcessRecord, "code" | "name">) {
  const id = uniqueId(toSlug(input.code) || "manufacturing-process", new Set(currentSnapshot.manufacturingProcesses.map((item) => item.id)));
  const process = { id, code: input.code, name: input.name, isActive: true } satisfies ManufacturingProcessRecord;
  replaceCurrentSnapshot({ ...currentSnapshot, manufacturingProcesses: [...currentSnapshot.manufacturingProcesses, process] });
  return process;
}

export function archiveManufacturingProcess(processId: string) {
  const process = currentSnapshot.manufacturingProcesses.find((item) => item.id === processId);
  if (!process) return null;
  const archived = { ...process, isActive: false };
  replaceCurrentSnapshot({ ...currentSnapshot, manufacturingProcesses: currentSnapshot.manufacturingProcesses.map((item) => item.id === processId ? archived : item) });
  return archived;
}

export function createMaterial(input: MaterialInput) {
  const materialIds = new Set(currentSnapshot.materials.map((material) => material.id));
  for (const record of currentSnapshot.machineQualifications ?? []) materialIds.add(record.machineId);
  const material: Material = {
    id: uniqueId(toSlug(input.name) || "material", materialIds),
    name: input.name,
    category: input.category,
    unit: input.unit,
    onHandQuantity: 0,
    reorderPoint: input.reorderPoint,
    location: input.location,
    preferredVendorId: input.preferredVendorId,
    notes: input.notes,
    ...(input.photoUrl ? { photoUrl: input.photoUrl } : {}),
  };

  replaceCurrentSnapshot({
    ...currentSnapshot,
    materials: [...currentSnapshot.materials, material],
  });

  recordAuditAction({
    operation: "create",
    entityType: "material",
    entityId: material.id,
    entityLabel: material.name,
  });

  return material;
}

export function updateMaterial(materialId: string, input: Partial<MaterialInput>) {
  const previousMaterial = currentSnapshot.materials.find((material) => material.id === materialId);
  if (!previousMaterial) {
    return null;
  }

  if ((input.unit && input.unit !== previousMaterial.unit) || (input.category === "tool" && previousMaterial.category !== "tool")) {
    const pieces = availablePieces((currentSnapshot.stockCuts ?? []).filter(row => row.materialId === materialId));
    if (pieces.length) cutConflict("Remove the existing piece marks before changing the catalog unit or converting stock to a tool.");
  }
  if ((input.category === "tool" || (input.unit !== undefined && input.unit !== previousMaterial.unit)) &&
      heldSpares(currentSnapshot.eventSpares ?? [], materialId, new Date().toISOString().slice(0, 10)) > 0) {
    throw Object.assign(new Error("Release active event reservations before changing this material’s unit or converting it to a tool."), { statusCode: 409 });
  }
  if (input.unit && input.unit !== previousMaterial.unit && currentSnapshot.physicalCounts?.some(row => row.materialId === materialId && row.approval)) {
    throw Object.assign(new Error("This material has reconciled stock in its recorded unit."), { statusCode: 409 });
  }

  const updatedMaterial: Material = {
    ...previousMaterial,
    name: input.name ?? previousMaterial.name,
    category: input.category ?? previousMaterial.category,
    unit: input.unit ?? previousMaterial.unit,
    reorderPoint: input.reorderPoint === undefined ? previousMaterial.reorderPoint : input.reorderPoint,
    location: input.location ?? previousMaterial.location,
    preferredVendorId: input.preferredVendorId === undefined ? previousMaterial.preferredVendorId : input.preferredVendorId,
    notes: input.notes ?? previousMaterial.notes,
    photoUrl: input.photoUrl === "" ? undefined : input.photoUrl ?? previousMaterial.photoUrl,
  };

  replaceCurrentSnapshot({
    ...currentSnapshot,
    materials: currentSnapshot.materials.map((material) =>
      material.id === materialId ? updatedMaterial : material,
    ),
  });

  recordAuditAction({
    operation: "update",
    entityType: "material",
    entityId: updatedMaterial.id,
    entityLabel: updatedMaterial.name,
    changedFields: collectChangedFields(
      previousMaterial,
      updatedMaterial,
    ),
  });

  return updatedMaterial;
}

export function eventSpareSheet(materialId: string) {
  const material = findMaterial(materialId);
  if (!material) throw Object.assign(new Error("Material not found."), { statusCode: 404 });
  const today = new Date().toISOString().slice(0, 10);
  const records = (currentSnapshot.eventSpares ?? []).filter(row => row.materialId === materialId);
  const held = heldSpares(records, materialId, today);
  return { records, today, held, onHand: material.onHandQuantity,
    available: material.onHandQuantity === null ? null : Number(Math.max(0, material.onHandQuantity - held).toFixed(12)) };
}

export function changeEventSpares(materialId: string, command: SpareCommand, actor: { id: string; name: string }) {
  const records = currentSnapshot.eventSpares ?? [];
  const material = currentSnapshot.materials.find(row => row.id === materialId);
  if (!material || material.category === "tool") throw Object.assign(new Error("Choose a stock material."), { statusCode: 404 });
  const fail = (message: string): never => { throw Object.assign(new Error(message), { statusCode: 409 }); };
  const recordedAt = new Date().toISOString();
  const today = recordedAt.slice(0, 10);
  const previous = records.flatMap(row => row.history.map(entry => ({ row, entry }))).find(({ entry }) => entry.command.operationId === command.operationId);
  if (previous) {
    if (previous.row.materialId === materialId && previous.entry.actorId === actor.id && isDeepStrictEqual(previous.entry.command, command)) return;
    fail("That spare operation was already used for a different change.");
  }
  const entry = { actorId: actor.id, actorName: actor.name, recordedAt, command };
  if (command.kind === "reserve") {
    const event = currentSnapshot.milestones.find(row => row.id === command.eventId && row.status !== "complete" && isPackingMilestone(row.type));
    if (!event) throw Object.assign(new Error("Choose an existing competition, practice or demo."), { statusCode: 400 });
    if (command.expiresOn < today) fail("Choose a release date today or later (UTC).");
    const available = eventSpareSheet(materialId).available;
    if (available === null || command.quantity > available) fail("There is insufficient unreserved stock. Refresh the material.");
    replaceCurrentSnapshot({ ...currentSnapshot, eventSpares: [...records, { id: command.operationId, materialId, unit: material.unit, eventId: event.id, eventTitle: event.title, expiresOn: command.expiresOn, history: [entry] }] });
    return;
  }
  const reservation = records.find(row => row.id === command.reservationId && row.materialId === materialId);
  if (!reservation) throw Object.assign(new Error("Spare reservation not found."), { statusCode: 404 });
  if (reservation.history.at(-1)?.command.operationId !== command.previousId || command.quantity > remainingSpare(reservation) || reservation.expiresOn < today) {
    fail("This reservation changed, expired, or has insufficient units. Refresh the material.");
  }
  const nextRecords = records.map(row => row === reservation ? { ...row, history: [...row.history, entry] } : row);
  if (command.kind === "release") {
    replaceCurrentSnapshot({ ...currentSnapshot, eventSpares: nextRecords });
    return;
  }
  if (material.onHandQuantity === null || material.onHandQuantity < heldSpares(records, materialId, today)) {
    fail("The shelf cannot cover all event reservations. Review the affected events and release uncovered units first.");
  }
  const movement = planManualMovement(material, currentSnapshot.materialTransactions, {
    operationId: "event-spare-" + command.operationId, movementType: "consumption", quantity: command.quantity,
    reason: "Event spare used at " + reservation.eventTitle,
  }, { referencesExist: true, recordedAt, actorMemberId: actor.id });
  if ("error" in movement || movement.replayed) throw Object.assign(new Error("Insufficient physical stock or conflicting movement. Check the ledger."), { statusCode: 409 });
  publishAuditedSnapshot({ ...currentSnapshot, eventSpares: nextRecords, materials: currentSnapshot.materials.map(row => row.id === materialId ? movement.material : row),
    materialTransactions: [...currentSnapshot.materialTransactions, movement.transaction] },
    { operation: "create", entityType: "material-transaction", entityId: movement.transaction.id, entityLabel: material.name, actorMemberId: actor.id });
}

export function getMaterialTransactions(materialId: string) {
  return currentSnapshot.materialTransactions.filter((transaction) => transaction.materialId === materialId).sort((a, b) => b.recordedAt.localeCompare(a.recordedAt));
}

export function createMaterialTransaction(
  materialId: string,
  input: ManualMaterialMovement,
  auditContext: AuditMutationContext = {},
) {
  const material = currentSnapshot.materials.find((candidate) => candidate.id === materialId);
  if (!material) return { error: "not-found" as const };
  const referencesExist = (!input.taskId || currentSnapshot.tasks.some(task => task.id === input.taskId)) &&
    (!input.projectId || currentSnapshot.projects.some(project => project.id === input.projectId));
  const movement = planManualMovement(material, currentSnapshot.materialTransactions, input, {
    referencesExist, actorMemberId: auditContext.actorMemberId ?? null, recordedAt: new Date().toISOString(),
  });
  if ("error" in movement || movement.replayed) return movement;
  if (input.movementType === "consumption" &&
      (movement.material.onHandQuantity ?? 0) < heldSpares(currentSnapshot.eventSpares ?? [], materialId, new Date().toISOString().slice(0, 10))) return { error: "reserved-stock" as const };
  const { transaction } = movement;
  replaceCurrentSnapshot({
    ...currentSnapshot,
    materials: currentSnapshot.materials.map((candidate) => candidate.id === materialId ? movement.material : candidate),
    materialTransactions: [...currentSnapshot.materialTransactions, transaction],
  });
  recordAuditAction({ operation: "create", entityType: "material-transaction", entityId: transaction.id, entityLabel: material.name, actorMemberId: auditContext.actorMemberId ?? null, requestId: auditContext.requestId ?? null });
  return { material: findMaterial(materialId), transaction, replayed: false as const };
}

export function getLinearStock(materialId: string) {
  const material = findMaterial(materialId);
  if (!material) throw Object.assign(new Error("Material not found."), { statusCode: 404 });
  if (!supportsLinearStock(material.unit) || material.category === "tool") throw Object.assign(new Error("Choose material inventoried by length."), { statusCode: 400 });
  const history = (currentSnapshot.stockCuts ?? []).filter(row => row.materialId === materialId);
  const movement = currentSnapshot.materialTransactions.filter(entry => entry.materialId === materialId).at(-1);
  const available = eventSpareSheet(materialId).available;
  return { material, available, pieces: availablePieces(history), history, anchor: {
    available, unit: material.unit, location: material.location, movementId: movement?.id ?? null, lastOperationId: history.at(-1)?.id ?? null,
  } };
}

function cutConflict(message: string): never {
  throw Object.assign(new Error(message), { statusCode: 409 });
}

export function layoutLinearStock(materialId: string, anchor: CutCommand["anchor"], list: CutList) {
  const sheet = getLinearStock(materialId);
  if (!isDeepStrictEqual(anchor, sheet.anchor)) cutConflict("Stock changed. Refresh the measured pieces and plan again.");
  const tracked = Number(sheet.pieces.reduce((sum, piece) => sum + piece.length, 0).toFixed(6));
  if (sheet.material.onHandQuantity === null || tracked > sheet.material.onHandQuantity) cutConflict("Reconcile the marked pieces with the physical shelf balance before cutting.");
  const layout = planCuts(sheet.pieces, list, Math.min(sheet.available ?? 0, MAX_MANUAL_MOVEMENT_QUANTITY));
  const plannedUse = Number(layout.allocation.reduce((sum, cut) => sum + cut.piece.length - cut.predicted, 0).toFixed(6));
  if (!layout.unplaced.length && plannedUse > MAX_MANUAL_MOVEMENT_QUANTITY) cutConflict("Split the job into smaller cut lists so each withdrawal fits the inventory ledger limit.");
  if (!layout.unplaced.length && (sheet.available === null || plannedUse > sheet.available)) cutConflict("The cut list would use stock reserved for an event. Reduce the list or release the hold before cutting.");
  return layout;
}

export function recordLinearStock(materialId: string, command: CutCommand, actorId: string) {
  const sheet = getLinearStock(materialId);
  const history = currentSnapshot.stockCuts ?? [];
  const replay = history.find(row => row.id === command.operationId);
  if (replay) {
    if (replay.materialId === materialId && replay.actorId === actorId && isDeepStrictEqual(replay.command, command)) return replay;
    cutConflict("This operation ID is already in use.");
  }
  if (!isDeepStrictEqual(command.anchor, sheet.anchor)) cutConflict("Stock changed. Refresh and check the marked lengths before recording.");
  const tracked = Number(sheet.pieces.reduce((sum, piece) => sum + piece.length, 0).toFixed(6));
  const balance = sheet.material.onHandQuantity;
  const at = new Date().toISOString();
  const row: CutRecord = { id: command.operationId, command, materialId, actorId, at, allocation: [] };
  if (command.type === "untrack") {
    if (!sheet.pieces.some(piece => piece.id === command.pieceId)) cutConflict("The marked piece is unavailable.");
  } else {
    if (balance === null || tracked > balance) cutConflict("Reconcile the shelf balance or remove missing piece marks first.");
    if (command.type === "measure") {
      if (Number((tracked + command.length).toFixed(6)) > balance) cutConflict("Measured pieces exceed the shelf balance.");
      if (sheet.pieces.some(piece => piece.mark.toLowerCase() === command.mark.toLowerCase())) cutConflict("This mark already identifies a piece on the shelf.");
    } else {
      const { allocation, unplaced } = layoutLinearStock(materialId, command.anchor, command.list);
      if (unplaced.length) cutConflict("Some parts do not fit the available individual lengths.");
      const measured = new Map(command.offcuts.map(piece => [piece.pieceId, piece.length]));
      if (measured.size !== allocation.length || measured.size !== command.offcuts.length) cutConflict("Enter one measured remainder per source piece.");
      let consumed = 0;
      for (const cut of allocation) {
        const actual = measured.get(cut.piece.id);
        const afterParts = Number((cut.piece.length - cut.parts.reduce((sum, part) => sum + part.length, 0)).toFixed(6));
        if (actual === undefined || actual > afterParts) cutConflict("The returned length plus finished parts cannot exceed the source length.");
        if (actual > cut.predicted && !command.measurementNote) cutConflict("Explain the measured return above the planned remainder.");
        consumed += cut.piece.length - actual;
      }
      if (Number(consumed.toFixed(6)) > MAX_MANUAL_MOVEMENT_QUANTITY) cutConflict("Measured consumption exceeds the inventory ledger limit. Split the cut list before recording.");
      if (sheet.available === null || Number(consumed.toFixed(6)) > sheet.available) cutConflict("Measured consumption exceeds free stock. Review event holds before recording.");
      row.allocation = allocation;
      const move = planManualMovement(sheet.material, currentSnapshot.materialTransactions, {
        movementType: "consumption", operationId: command.operationId, quantity: Number(consumed.toFixed(6)), reason: "Cut list: " + command.list.job,
      }, { referencesExist: true, actorMemberId: actorId, recordedAt: at });
      if ("error" in move || move.replayed) cutConflict(move.error ?? "This movement ID already exists.");
      publishAuditedSnapshot({ ...currentSnapshot, stockCuts: [...history, row],
        materialTransactions: [...currentSnapshot.materialTransactions, move.transaction],
        materials: currentSnapshot.materials.map(item => item.id === materialId ? move.material : item),
      }, { operation: "create", entityType: "material-transaction", entityId: move.transaction.id, entityLabel: sheet.material.name, actorMemberId: actorId });
      return row;
    }
  }
  replaceCurrentSnapshot({ ...currentSnapshot, stockCuts: [...history, row] });
  return row;
}

export function materialCountSheet(materialId: string) {
  const material = findMaterial(materialId);
  if (!material) throw Object.assign(new Error("Material not found."), { statusCode: 404 });
  const history = (currentSnapshot.physicalCounts ?? []).filter(row => row.materialId === materialId);
  const movement = currentSnapshot.materialTransactions.filter(row => row.materialId === materialId).at(-1);
  return { material, previousMovementId: movement?.id ?? null, previousCountId: history.at(-1)?.id ?? null, history };
}

export function observeMaterialCount(materialId: string, observation: CountObservation, counterId: string) {
  const sheet = materialCountSheet(materialId);
  const all = currentSnapshot.physicalCounts ?? [];
  const previous = all.find(row => row.id === observation.operationId);
  if (previous) {
    if (previous.materialId === materialId && previous.counterId === counterId && isDeepStrictEqual(previous.observation, observation)) return previous;
    throw Object.assign(new Error("Count operation ID already used."), { statusCode: 409 });
  }
  if (sheet.previousMovementId !== observation.previousMovementId || sheet.previousCountId !== observation.previousCountId ||
      sheet.material.unit !== observation.unit || sheet.material.location !== observation.location) {
    throw Object.assign(new Error("Stock, location or another count changed. Reload and recount before submitting."), { statusCode: 409 });
  }
  const row: PhysicalCount = { id: observation.operationId, materialId, observation, counterId, observedAt: new Date().toISOString(),
    expectedQuantity: sheet.material.onHandQuantity, approval: null };
  replaceCurrentSnapshot({ ...currentSnapshot, physicalCounts: [...all, row] });
  return row;
}

export function approveMaterialCount(materialId: string, countId: string, reviewerId: string) {
  const sheet = materialCountSheet(materialId);
  const row = sheet.history.find(count => count.id === countId);
  if (!row) throw Object.assign(new Error("Count not found."), { statusCode: 404 });
  if (row.approval) return row;
  const obs = row.observation;
  if (row.id !== sheet.previousCountId || obs.previousMovementId !== sheet.previousMovementId ||
      sheet.material.location !== obs.location || sheet.material.unit !== obs.unit) {
    throw Object.assign(new Error("The observed count is stale. Record a fresh count."), { statusCode: 409 });
  }
  const recordedAt = new Date().toISOString();
  const approval = { at: recordedAt, reviewerId };
  const saved = { ...row, approval };
  const transaction: MaterialTransaction = {
    id: uniqueId("material-count-" + countId, new Set(currentSnapshot.materialTransactions.map(t => t.id))),
    operationId: uniqueId("count-" + countId, new Set(currentSnapshot.materialTransactions.filter(t => t.materialId === materialId).map(t => t.operationId))),
    movementType: "physical-count", materialId, countedQuantity: obs.countedQuantity,
    quantityDelta: null, recordedAt, actorMemberId: reviewerId, reason: obs.note || "Physical count verified",
  };
  publishAuditedSnapshot({ ...currentSnapshot, materialTransactions: [...currentSnapshot.materialTransactions, transaction],
    physicalCounts: (currentSnapshot.physicalCounts ?? []).map(count => count.id === countId ? saved : count),
    materials: currentSnapshot.materials.map(item => item.id === materialId ? { ...item, onHandQuantity: obs.countedQuantity } : item),
  }, { operation: "create", entityType: "material-transaction", entityId: transaction.id, entityLabel: sheet.material.name, actorMemberId: reviewerId });
  return saved;
}

export function getPitLoans() {
  return currentSnapshot.pitLoans ?? [];
}

export function postPitLoan(input: IssueEquipment | ReceiveEquipment, loanId: string | null, actor: AuditMutationContext) {
  const rows = getPitLoans();
  const existing = rows.find(row => row.id === (loanId ?? input.operationId));
  const received = "materialId" in input ? null : existing?.returns.find(row => row.id === input.operationId);
  const returning = !("materialId" in input);
  if (returning && !existing) throw Object.assign(new Error("Loan not found."), { statusCode: 404 });
  if (existing && !returning && existing.materialId === input.materialId && existing.team === input.team &&
      existing.disposition === input.disposition && existing.quantity === input.quantity && existing.due === input.due) return existing;
  if (received && received.quantity === input.quantity) return existing!;
  if (rows.some(row => row.id === input.operationId || row.returns.some(r => r.id === input.operationId))) {
    throw Object.assign(new Error("Operation ID already used for a different transaction."), { statusCode: 409 });
  }
  const materialId = "materialId" in input ? input.materialId : existing!.materialId;
  const material = findMaterial(materialId);
  if (!material) throw Object.assign(new Error("Inventory item not found."), { statusCode: 404 });
  if ((!returning && input.disposition === "donation" && material.category === "tool") ||
      (returning && (existing!.disposition !== "loan" || existing!.quantity - existing!.returns.reduce((sum, entry) => sum + entry.quantity, 0) < input.quantity))) {
    throw Object.assign(new Error("This quantity or disposition is unavailable."), { statusCode: 409 });
  }
  const at = new Date().toISOString();
  const actorMemberId = actor.actorMemberId ?? null;
  const row: PitLoan = "materialId" in input ? {
    id: input.operationId, materialId, team: input.team, disposition: input.disposition,
    quantity: input.quantity, due: input.due, issuedAt: at, actorMemberId, returns: [],
  } : { ...existing!, returns: [...existing!.returns, { id: input.operationId, quantity: input.quantity, at, actorMemberId }] };
  if (!returning && input.quantity > (eventSpareSheet(materialId).available ?? 0)) {
    throw Object.assign(new Error("Insufficient unreserved stock for this loan or donation."), { statusCode: 409 });
  }
  const move = planManualMovement(material, currentSnapshot.materialTransactions, {
    operationId: input.operationId, movementType: "adjustment", adjustmentDirection: returning ? "increase" : "decrease",
    quantity: input.quantity, reason: (returning ? "Return from" : row.disposition === "loan" ? "Loan to" : "Donation to") + " team " + row.team,
  }, { referencesExist: true, actorMemberId, recordedAt: at });
  if ("error" in move || move.replayed) throw Object.assign(new Error("error" in move ? move.error : "Stock operation already used."), { statusCode: 409 });
  publishAuditedSnapshot({
    ...currentSnapshot, materials: currentSnapshot.materials.map(item => item.id === materialId ? move.material : item),
    materialTransactions: [...currentSnapshot.materialTransactions, move.transaction],
    pitLoans: existing ? rows.map(item => item.id === row.id ? row : item) : [...rows, row],
  }, { operation: "create", entityType: "material-transaction", entityId: move.transaction.id, entityLabel: material.name, actorMemberId });
  return row;
}

export function removeMaterial(materialId: string) {
  const material = currentSnapshot.materials.find(
    (candidate) => candidate.id === materialId,
  );
  if (!material) {
    return null;
  }

  if (
    currentSnapshot.stockCuts?.some(row => row.materialId === materialId) ||
    currentSnapshot.eventSpares?.some(row => row.materialId === materialId) ||
    currentSnapshot.physicalCounts?.some(count => count.materialId === materialId) ||
    currentSnapshot.materialTransactions.some((transaction) => transaction.materialId === materialId) ||
    currentSnapshot.purchaseItems.some((item) => item.materialId === materialId) ||
    currentSnapshot.partDefinitions.some((part) => part.materialId === materialId) ||
    currentSnapshot.tasks.some((task) =>
      task.manufacturingDetails?.material.kind === "inventory-material" &&
      task.manufacturingDetails.material.materialId === materialId
    )
  ) {
    return { error: "referenced" as const };
  }

  replaceCurrentSnapshot({
    ...currentSnapshot,
    materials: currentSnapshot.materials.filter(
      (candidate) => candidate.id !== materialId,
    ),
  });

  recordAuditAction({
    operation: "delete",
    entityType: "material",
    entityId: material.id,
    entityLabel: material.name,
  });

  return material;
}

export function createArtifact(input: ArtifactInput) {
  const artifactIds = new Set(currentSnapshot.artifacts.map((artifact) => artifact.id));
  const artifact: Artifact = {
    id: uniqueId(toSlug(input.title) || "artifact", artifactIds),
    projectId: input.projectId,
    targetRefs: input.targetRefs?.map((ref) => ({ ...ref })) ?? [{ kind: "project", id: input.projectId }],
    kind: input.kind,
    title: input.title,
    summary: input.summary,
    status: input.status,
    uri: input.uri,
    updatedAt: input.updatedAt,
  };

  const nextSnapshot = {
    ...currentSnapshot,
    artifacts: [...currentSnapshot.artifacts, artifact],
  };
  replaceCurrentSnapshot(markTaskCompletionScopeChanged(nextSnapshot, tasksAffectedByArtifact(artifact, currentSnapshot)));

  recordAuditAction({
    operation: "create",
    entityType: "artifact",
    entityId: artifact.id,
    entityLabel: artifact.title,
    projectId: artifact.projectId,
  });

  return artifact;
}

export function updateArtifact(artifactId: string, input: Partial<ArtifactInput>) {
  const previousArtifact = currentSnapshot.artifacts.find((artifact) => artifact.id === artifactId);
  if (!previousArtifact) {
    return null;
  }

  const updatedArtifact: Artifact = {
    ...previousArtifact,
    ...input,
  };

  const previousTargets = previousArtifact.targetRefs.map((ref) => `${ref.kind}:${ref.id}`);
  const updatedTargets = updatedArtifact.targetRefs.map((ref) => `${ref.kind}:${ref.id}`);
  const changedTaskIds = sameTargetSet(previousTargets, updatedTargets)
    ? new Set<string>()
    : new Set([...tasksAffectedByArtifact(previousArtifact, currentSnapshot), ...tasksAffectedByArtifact(updatedArtifact, currentSnapshot)]);
  const nextSnapshot = {
    ...currentSnapshot,
    artifacts: currentSnapshot.artifacts.map((artifact) =>
      artifact.id === artifactId ? updatedArtifact : artifact,
    ),
  };
  replaceCurrentSnapshot(markTaskCompletionScopeChanged(nextSnapshot, changedTaskIds));

  recordAuditAction({
    operation: "update",
    entityType: "artifact",
    entityId: updatedArtifact.id,
    entityLabel: updatedArtifact.title,
    projectId: updatedArtifact.projectId,
    changedFields: collectChangedFields(
      previousArtifact,
      updatedArtifact,
    ),
  });

  return updatedArtifact;
}

export function removeArtifact(artifactId: string) {
  const artifact = currentSnapshot.artifacts.find(
    (candidate) => candidate.id === artifactId,
  );
  if (!artifact) {
    return null;
  }

  const nextSnapshot = {
    ...currentSnapshot,
    artifacts: currentSnapshot.artifacts.filter(
      (candidate) => candidate.id !== artifactId,
    ),
    designIterations: currentSnapshot.designIterations,
  };
  replaceCurrentSnapshot(markTaskCompletionScopeChanged(nextSnapshot, tasksAffectedByArtifact(artifact, currentSnapshot)));

  recordAuditAction({
    operation: "delete",
    entityType: "artifact",
    entityId: artifact.id,
    entityLabel: artifact.title,
    projectId: artifact.projectId,
  });

  return artifact;
}

export function createSubsystem(input: SubsystemInput, auditContext: AuditMutationContext = {}) {
  const subsystemIds = new Set(currentSnapshot.subsystems.map((subsystem) => subsystem.id));
  const subsystem: Subsystem = {
    id: uniqueId(toSlug(input.name) || "subsystem", subsystemIds),
    ...normalizePmCadProvenance(input),
    layoutX: input.layoutX ?? null,
    layoutY: input.layoutY ?? null,
    layoutZone: input.layoutZone ?? "unplaced",
    layoutView: input.layoutView ?? "top",
    sortOrder: input.sortOrder ?? null,
    projectId: input.projectId,
    name: input.name,
    serialAlias: normalizeSubsystemSerialAlias(input.serialAlias),
    color: normalizeWorkspaceColor(input.color),
    description: input.description,
    photoUrl: input.photoUrl ?? "",
    iteration: normalizeIteration(input.iteration),
    isArchived: input.isArchived ?? false,
    isCore: false,
    parentSubsystemId: input.parentSubsystemId,
    responsibleEngineerId: input.responsibleEngineerId,
    mentorIds: input.mentorIds,
  };

  const integrationTask = createSubsystemIntegrationTask(subsystem, auditContext);

  const candidate = normalizeSnapshotTaskSerials({
    ...currentSnapshot,
    subsystems: [...currentSnapshot.subsystems, subsystem],
    tasks: integrationTask ? [...currentSnapshot.tasks, integrationTask] : currentSnapshot.tasks,
  });
  if (integrationTask) assertTaskLinks(integrationTask, false, candidate);

  const audits: Parameters<typeof buildAuditAction>[0][] = [{
    operation: "create",
    entityType: "subsystem",
    entityId: subsystem.id,
    entityLabel: subsystem.name,
    projectId: subsystem.projectId,
    subsystemId: subsystem.id,
    memberIds: [subsystem.responsibleEngineerId, ...subsystem.mentorIds],
    actorMemberId: subsystem.responsibleEngineerId,
    ...auditContext,
  }];

  if (integrationTask) {
    audits.push({
      operation: "create",
      entityType: "task",
      entityId: integrationTask.id,
      entityLabel: integrationTask.title,
      projectId: integrationTask.projectId,
      subsystemId: integrationTask.subsystemIds[0] ?? "",
      taskId: integrationTask.id,
      memberIds: [integrationTask.ownerId, ...integrationTask.assigneeIds, integrationTask.mentorId],
      actorMemberId: integrationTask.ownerId,
      ...auditContext,
    });
  }

  publishAuditedSnapshot(candidate, ...audits);
  return subsystem;
}

export function updateSubsystem(subsystemId: string, input: Partial<SubsystemInput>) {
  const currentSubsystem = currentSnapshot.subsystems.find(
    (subsystem) => subsystem.id === subsystemId,
  );
  if (!currentSubsystem) {
    return null;
  }

  if (input.projectId !== undefined && input.projectId !== currentSubsystem.projectId) {
    throw Object.assign(new Error("Subsystems cannot move between projects; create a subsystem in the destination project."), { statusCode: 409 });
  }

  const nextParentSubsystemId = currentSubsystem.isCore
    ? null
    : input.parentSubsystemId === undefined
      ? currentSubsystem.parentSubsystemId
      : input.parentSubsystemId;
  const nextColor =
    input.color === undefined ? currentSubsystem.color : normalizeWorkspaceColor(input.color);
  const nextSerialAlias =
    input.serialAlias === undefined
      ? currentSubsystem.serialAlias
      : normalizeSubsystemSerialAlias(input.serialAlias);

  const updatedSubsystem: Subsystem = {
    ...currentSubsystem,
    ...input,
    ...normalizePmCadProvenance({
      ...currentSubsystem,
      ...input,
      cadEditedAfterImport: markPmCadEditedAfterImport(currentSubsystem, input),
    }),
    serialAlias: nextSerialAlias,
    color: nextColor,
    iteration:
      input.iteration === undefined
        ? currentSubsystem.iteration
        : normalizeIteration(input.iteration),
    parentSubsystemId: nextParentSubsystemId,
  };

  replaceCurrentSnapshot({
    ...currentSnapshot,
    subsystems: currentSnapshot.subsystems.map((subsystem) =>
      subsystem.id === subsystemId ? updatedSubsystem : subsystem,
    ),
  });

  replaceCurrentSnapshot(normalizeSnapshotTaskSerials(currentSnapshot));

  recordAuditAction({
    operation: "update",
    entityType: "subsystem",
    entityId: updatedSubsystem.id,
    entityLabel: updatedSubsystem.name,
    projectId: updatedSubsystem.projectId,
    subsystemId: updatedSubsystem.id,
    memberIds: [updatedSubsystem.responsibleEngineerId, ...updatedSubsystem.mentorIds],
    actorMemberId: updatedSubsystem.responsibleEngineerId,
    changedFields: collectChangedFields(
      currentSubsystem,
      updatedSubsystem,
    ),
  });

  return updatedSubsystem;
}

export function getRobotConfigurations(subsystemId: string) {
  const subsystem = currentSnapshot.subsystems.find(row => row.id === subsystemId);
  const project = currentSnapshot.projects.find(row => row.id === subsystem?.projectId && row.projectType === "robot");
  if (!subsystem || !project) throw Object.assign(new Error("Robot subsystem not found."), { statusCode: 404 });
  const installed: FittedPart[] = [];
  const definitions = new Map(currentSnapshot.partDefinitions.map(part => [part.id, part]));
  for (const part of currentSnapshot.partInstances) {
    if (part.location.kind !== "installed" || part.location.subsystemId !== subsystemId) continue;
    const definition = definitions.get(part.partDefinitionId);
    if (definition) installed.push({ instanceId: part.id, definitionId: definition.id, mechanismId: part.location.mechanismId, name: definition.name, revision: definition.revision, installed: true });
  }
  installed.sort((a, b) => a.instanceId.localeCompare(b.instanceId));
  const basis = createHash("sha256").update(JSON.stringify(installed)).digest("hex");
  const history = (currentSnapshot.robotConfigurations ?? []).filter(config => config.subsystemId === subsystemId && config.projectId === project.id);
  const slots = new Map<string, FittedPart>();
  for (const record of history) for (const part of record.parts) slots.set(part.instanceId, part);
  for (const part of installed) slots.set(part.instanceId, part);
  const results = currentSnapshot.testResults.filter(result => result.projectId === project.id).flatMap(result => {
    const subsystemWide = result.targetRefs.some(ref => ref.kind === "subsystem" && ref.id === subsystemId);
    const instanceIds = [...slots.values()].filter(part => result.inspectedPartInstanceIds
      ? result.inspectedPartInstanceIds.includes(part.instanceId)
      : result.targetRefs.some(ref => (ref.kind === "part-instance" && ref.id === part.instanceId)
        || (ref.kind === "part-definition" && ref.id === part.definitionId)
        || (ref.kind === "mechanism" && ref.id === part.mechanismId))).map(part => part.instanceId);
    const evidenceBasis = createHash("sha256").update(JSON.stringify([result, subsystemWide, instanceIds.sort()])).digest("hex");
    return subsystemWide || instanceIds.length ? [{ id: result.id, title: result.title, status: result.status, basis: evidenceBasis, targetRevisions: result.targetRevisions ?? {}, instanceIds: result.inspectedPartInstanceIds?.length ? [...result.inspectedPartInstanceIds] : instanceIds, subsystemWide }] : [];
  });
  return { installed, basis, history, results, name: subsystem.name, projectId: project.id, seasonId: project.seasonId };
}

export function saveRobotConfiguration(subsystemId: string, request: ConfigurationRequest, actor: { id: string; name: string }) {
  const sheet = getRobotConfigurations(subsystemId);
  const all = currentSnapshot.robotConfigurations ?? [];
  const previous = all.find(row => row.id === request.operationId);
  const conflict = (message: string): never => { throw Object.assign(new Error(message), { statusCode: 409 }); };
  if (previous) {
    if (previous.subsystemId === subsystemId && previous.actorId === actor.id && isDeepStrictEqual(previous.request, request)) return previous;
    return conflict("This capture ID already identifies another configuration.");
  }
  const source = request.sourceId ? sheet.history.find(row => row.id === request.sourceId) : null;
  if ((request.sourceId && !source) || request.basis !== sheet.basis) return conflict("The source configuration changed. Refresh and check the fitted hardware.");
  const base = new Map((source?.parts ?? sheet.installed).map(part => [part.instanceId, part]));
  for (const id of request.additions) {
    const part = sheet.installed.find(candidate => candidate.instanceId === id);
    if (!source || base.has(id) || !part) return conflict("Choose an additional component installed on this subsystem.");
    base.set(id, part);
  }
  const changes = new Map(request.changes.map(row => [row.instanceId, row]));
  if (changes.size !== request.changes.length || request.changes.some(row => !base.has(row.instanceId))) {
    return conflict("Check each fitted component against the chosen source.");
  }
  const parts = [...base.values()].map(part => ({ ...part, ...changes.get(part.instanceId) }));
  const fitted = parts.filter(part => part.installed);
  if (!fitted.length) return conflict("A configuration needs at least one fitted component.");
  const selected = new Map(request.evidence.map(ref => [ref.id, ref.basis]));
  const results = sheet.results.filter(result => {
    if (result.basis !== selected.get(result.id)) return false;
    const targets = fitted.filter(part => result.instanceIds.includes(part.instanceId));
    if ((!result.subsystemWide || result.instanceIds.length > 0) && !targets.length) return false;
    return targets.every(part => part.revision && result.targetRevisions[part.definitionId] === part.revision)
      && (result.instanceIds.length > 0 || fitted.every(part => !(part.definitionId in result.targetRevisions) || result.targetRevisions[part.definitionId] === part.revision));
  });
  if (results.length !== request.evidence.length) return conflict("A selected test changed or no longer covers these fitted revisions. Refresh and review the evidence.");
  const row: Configuration = { id: request.operationId, request, parts, results, subsystemId, projectId: sheet.projectId, subsystemName: sheet.name,
    actorId: actor.id, actorName: actor.name, capturedAt: new Date().toISOString() };
  replaceCurrentSnapshot({ ...currentSnapshot, robotConfigurations: [...all, row] });
  return row;
}

export function robotFaultSheet(subsystemId: string) {
  const subsystem = currentSnapshot.subsystems.find(row => row.id === subsystemId);
  const project = currentSnapshot.projects.find(row => row.id === subsystem?.projectId && row.projectType === "robot");
  if (!subsystem || !project) throw Object.assign(new Error("Robot subsystem not found."), { statusCode: 404 });
  const components = currentSnapshot.partInstances.filter(row => partInstanceSubsystemId(row) === subsystemId).map(row => {
    const part = currentSnapshot.partDefinitions.find(def => def.id === row.partDefinitionId);
    return { id: row.id, label: (part ? part.name + " " + part.revision + " · " : "") + row.id };
  });
  const cases = (currentSnapshot.robotFaults ?? []).filter(row => row.subsystemId === subsystemId && row.projectId === project.id);
  return { cases: cases.map(row => ({ ...row, state: faultState(row) })), components, seasonId: project.seasonId, projectId: project.id };
}

export function recordRobotFault(subsystemId: string, command: FaultCommand, actor: { id: string; name: string }) {
  const sheet = robotFaultSheet(subsystemId);
  const cases = currentSnapshot.robotFaults ?? [];
  const id = command.kind === "observe" ? command.operationId : command.caseId;
  const existing = cases.find(row => row.id === id);
  const fail = (message: string): never => { throw Object.assign(new Error(message), { statusCode: 409 }); };
  if (existing && (existing.subsystemId !== subsystemId || existing.projectId !== sheet.projectId)) return fail("Investigation belongs to a different robot subsystem.");
  const prior = existing?.entries.find(row => row.command.operationId === command.operationId);
  if (existing && prior) {
    if (prior.actorId === actor.id && isDeepStrictEqual(command, prior.command)) return existing;
    return fail("A different entry already used this operation ID.");
  }
  let componentLabel: string | null = null;
  if (command.kind === "observe") {
    if (existing) return fail("An investigation already uses this ID.");
    if (command.componentId) {
      const part = sheet.components.find(row => row.id === command.componentId);
      if (!part) return fail("The selected component is no longer associated with this subsystem.");
      componentLabel = part.label;
    }
  } else {
    if (!existing) throw Object.assign(new Error("Investigation not found."), { statusCode: 404 });
    if (existing.entries.at(-1)?.command.operationId !== command.previousEntryId) return fail("The investigation changed. Refresh its history before signing.");
    const state = faultState(existing);
    if (state === "closed" && !(command.kind === "check" && command.outcome === "symptom-returned")) return fail("Record a recurrence to reopen a closed investigation.");
    if (command.kind === "close" && state !== "monitoring") return fail("Record a check in which the symptom was not reproduced before closing.");
  }
  const entry = { at: new Date().toISOString(), actorId: actor.id, actorName: actor.name, command, componentLabel };
  const saved: RobotFault = { id, projectId: sheet.projectId, subsystemId, entries: [...(existing?.entries ?? []), entry] };
  replaceCurrentSnapshot({ ...currentSnapshot, robotFaults: existing ? cases.map(row => row.id === id ? saved : row) : [...cases, saved] });
  return saved;
}

export function removeSubsystem(subsystemId: string) {
  const subsystem = currentSnapshot.subsystems.find(
    (candidate) => candidate.id === subsystemId,
  );
  if (!subsystem) {
    return null;
  }

  const subsystemIdsToRemove = new Set([subsystemId]);
  let foundDescendant = true;
  while (foundDescendant) {
    foundDescendant = false;
    for (const candidate of currentSnapshot.subsystems) {
      if (
        candidate.parentSubsystemId &&
        subsystemIdsToRemove.has(candidate.parentSubsystemId) &&
        !subsystemIdsToRemove.has(candidate.id)
      ) {
        subsystemIdsToRemove.add(candidate.id);
        foundDescendant = true;
      }
    }
  }

  if (currentSnapshot.robotConfigurations?.some(row => subsystemIdsToRemove.has(row.subsystemId))) {
    throw Object.assign(new Error("Archive subsystems with recorded configurations to preserve their test evidence."), { statusCode: 409 });
  }
  if (currentSnapshot.robotFaults?.some(row => subsystemIdsToRemove.has(row.subsystemId))) {
    throw Object.assign(new Error("Archive subsystems with recorded fault investigations to retain the case history."), { statusCode: 409 });
  }
  const mechanismIdsToRemove = new Set(
    currentSnapshot.mechanisms
      .filter((mechanism) => subsystemIdsToRemove.has(mechanism.subsystemId))
      .map((mechanism) => mechanism.id),
  );
  const partInstanceIdsToRemove = new Set(
    currentSnapshot.partInstances
      .filter(
        (partInstance) =>
          subsystemIdsToRemove.has(partInstanceSubsystemId(partInstance) ?? "") ||
          mechanismIdsToRemove.has(partInstanceMechanismId(partInstance) ?? ""),
      )
      .map((partInstance) => partInstance.id),
  );
  assertPartInstancesHaveNoReceiptHistory(partInstanceIdsToRemove);
  const taskIdsToRemove = new Set(
    currentSnapshot.tasks
      .filter(
        (task) =>
          task.subsystemIds.some((candidate) => subsystemIdsToRemove.has(candidate)) ||
          task.mechanismIds.some((candidate) => mechanismIdsToRemove.has(candidate)) ||
          task.partInstanceIds.some((candidate) => partInstanceIdsToRemove.has(candidate)),
      )
      .map((task) => task.id),
  );
  assertTasksHaveNoRetainedReferences(taskIdsToRemove);
  assertTasksHaveNoCorrectiveLinks(taskIdsToRemove);
  const risksToRemove = currentSnapshot.risks.filter((risk) =>
    ((risk.source.kind === "task" || risk.source.kind === "manufacturing-details") && taskIdsToRemove.has(risk.source.id)) ||
    (risk.mitigationTaskId !== null && taskIdsToRemove.has(risk.mitigationTaskId)) ||
    risk.relatedTargets.some((target) => (target.kind === "mechanism" && mechanismIdsToRemove.has(target.id)) || (target.kind === "part-instance" && partInstanceIdsToRemove.has(target.id))),
  );
  const riskIdsToRemove = new Set(risksToRemove.map((risk) => risk.id));
  assertRisksHaveNoCorrectiveFindingLinks(riskIdsToRemove);

  replaceCurrentSnapshot({
    ...currentSnapshot,
    subsystems: currentSnapshot.subsystems.filter(
      (candidate) => !subsystemIdsToRemove.has(candidate.id),
    ),
    mechanisms: currentSnapshot.mechanisms.filter(
      (mechanism) => !mechanismIdsToRemove.has(mechanism.id),
    ),
    partInstances: currentSnapshot.partInstances.filter(
      (partInstance) => !partInstanceIdsToRemove.has(partInstance.id),
    ),
    tasks: currentSnapshot.tasks.filter((task) => !taskIdsToRemove.has(task.id)),
    taskDependencies: currentSnapshot.taskDependencies.filter((dependency) => !taskIdsToRemove.has(dependency.taskId)),
    workLogs: currentSnapshot.workLogs.filter(
      (workLog) => !taskIdsToRemove.has(workLog.taskId),
    ),
    milestones: currentSnapshot.milestones.map((milestone) => milestone),
    qaReports: currentSnapshot.qaReports.filter(
      (report) => !report.targetRefs.some((ref) => ref.kind === "task" && taskIdsToRemove.has(ref.id)),
    ),
    qaRequests: getQaRequests().map((request) => ({ ...request, targetRefs: request.targetRefs.map((ref) => ({ ...ref })) })).filter(
      (request) => !request.targetRefs.some((ref) => ref.kind === "task" && taskIdsToRemove.has(ref.id)),
    ),
    risks: currentSnapshot.risks.filter((risk) => !riskIdsToRemove.has(risk.id)),
  });

  recordAuditAction({
    operation: "delete",
    entityType: "subsystem",
    entityId: subsystem.id,
    entityLabel: subsystem.name,
    projectId: subsystem.projectId,
    subsystemId: subsystem.id,
    memberIds: [subsystem.responsibleEngineerId, ...subsystem.mentorIds],
    actorMemberId: subsystem.responsibleEngineerId,
  });

  return subsystem;
}

function assertTasksHaveNoRetainedReferences(taskIds: ReadonlySet<string>) {
  assertNoActiveShopAppointments(taskIds);

  if (currentSnapshot.fabricationReleases?.some(entry => taskIds.has(entry.taskId))) {
    throw Object.assign(new Error("Tasks with signed external fabrication releases retain their drawing and inspection history."), { statusCode: 409 });
  }
  if (currentSnapshot.materialTransactions.some((entry) => entry.taskId && taskIds.has(entry.taskId))) {
    throw Object.assign(new Error("Tasks referenced by material history cannot be deleted."), { statusCode: 409 });
  }
  const linkedItems = currentSnapshot.purchaseItems.filter((item) => item.taskId !== null && taskIds.has(item.taskId));
  if (linkedItems.length > 0) {
    throw Object.assign(
      new Error("Retarget or remove linked purchase items before deleting these tasks."),
      { statusCode: 409 },
    );
  }
}

function assertTasksHaveNoCorrectiveLinks(taskIds: ReadonlySet<string>) {
  const reportIdsToRemove = new Set(currentSnapshot.qaReports
    .filter((report) => report.targetRefs.some((ref) => ref.kind === "task" && taskIds.has(ref.id)))
    .map((report) => report.id));
  const reportDeletionLosesCorrectiveHistory = currentSnapshot.qaReports.some((report) => reportIdsToRemove.has(report.id) && (report.followUpTaskId != null || report.followUpRiskId != null)) ||
    [...currentSnapshot.qaFindings, ...currentSnapshot.testFindings].some((finding) => finding.reportId != null && reportIdsToRemove.has(finding.reportId));
  const referenced = reportDeletionLosesCorrectiveHistory ||
    currentSnapshot.qaReports.some((report) => report.followUpTaskId != null && taskIds.has(report.followUpTaskId)) ||
    [...currentSnapshot.qaFindings, ...currentSnapshot.testFindings].some((finding) => finding.correctiveTaskId != null && taskIds.has(finding.correctiveTaskId)) ||
    currentSnapshot.risks.some((risk) => risk.mitigationTaskId != null && taskIds.has(risk.mitigationTaskId));
  if (referenced) {
    throw Object.assign(
      new Error("Retarget or remove linked corrective QA and risk-mitigation references before deleting these tasks."),
      { statusCode: 409 },
    );
  }
}

function assertRisksHaveNoCorrectiveFindingLinks(riskIds: ReadonlySet<string>) {
  const referenced = currentSnapshot.qaReports.some((report) => report.followUpRiskId != null && riskIds.has(report.followUpRiskId)) ||
    [...currentSnapshot.qaFindings, ...currentSnapshot.testFindings].some((finding) => finding.riskId != null && riskIds.has(finding.riskId));
  if (referenced) {
    throw Object.assign(
      new Error("This risk is referenced by corrective QA report or finding history and cannot be deleted."),
      { statusCode: 409 },
    );
  }
}

function assertPartInstancesHaveNoReceiptHistory(partInstanceIds: ReadonlySet<string>) {
  if (partInstancesHaveReceiptHistory(partInstanceIds)) {
    throw Object.assign(
      new Error("Part instances recorded in purchase receipt history cannot be deleted."),
      { statusCode: 409 },
    );
  }
}

function partInstancesHaveReceiptHistory(partInstanceIds: ReadonlySet<string>) {
  return currentSnapshot.purchaseItems.some((item) =>
    (item.receipts ?? []).some((receipt) => receipt.partInstanceIds.some((id) => partInstanceIds.has(id))),
  );
}

function assertPartInstanceDefinitionHasNoReceiptHistory(partInstanceId: string) {
  if (partInstancesHaveReceiptHistory(new Set([partInstanceId]))) {
    throw Object.assign(
      new Error("Part instances recorded in purchase receipt history cannot be reassigned to another part definition."),
      { statusCode: 409 },
    );
  }
}

export function createPartDefinition(input: PartDefinitionInput, auditContext: AuditMutationContext = {}) {
  const fallbackSeasonId = currentSnapshot.seasons[0]?.id ?? "default-season";
  const seasonId = input.seasonId ?? fallbackSeasonId;
  const activeSeasonIds = uniqueIds([...(input.activeSeasonIds ?? []), seasonId]);
  const partDefinitionIds = new Set(
    currentSnapshot.partDefinitions.map((partDefinition) => partDefinition.id),
  );
  const partNumber = resolvePartNumberForNewPartDefinition(
    input.partNumber,
    input.isHardware ?? false,
  );
  const partDefinition: PartDefinition = {
    id: uniqueId(toSlug(input.name) || "part-definition", partDefinitionIds),
    ...normalizePmCadProvenance(input),
    seasonId,
    activeSeasonIds: activeSeasonIds.length > 0 ? activeSeasonIds : [seasonId],
    name: input.name,
    partNumber,
    vendorPartNumbers: input.vendorPartNumbers ?? {},
    isHardware: input.isHardware ?? false,
    revision: input.revision,
    iteration: normalizeIteration(input.iteration),
    isArchived: input.isArchived ?? false,
    type: input.type,
    defaultAcquisitionMethod: input.defaultAcquisitionMethod,
    materialId: input.materialId,
    description: input.description,
    photoUrl: input.photoUrl ?? "",
  };

  replaceCurrentSnapshot({
    ...currentSnapshot,
    partDefinitions: [...currentSnapshot.partDefinitions, partDefinition],
  });

  recordAuditAction({
    operation: "create",
    entityType: "part-definition",
    entityId: partDefinition.id,
    entityLabel: partDefinition.name,
    detailsJson: getSeasonAuditDetails(partDefinition),
    ...auditContext,
  });

  return partDefinition;
}

export interface PartAcquisitionPlan {
  method: "manufacture" | "purchase-cots";
  requestedById: string | null;
  task: TaskInput;
}

// Compose in a private synchronous draft: even tutorial sessions publish only
// after every command succeeds. The enclosing request owns durable commit.
export function createPartDefinitionWithAcquisition(
  definition: PartDefinitionInput,
  plan: PartAcquisitionPlan | null,
  auditContext: AuditMutationContext,
) {
  const draft: SnapshotState = { current: activeSnapshotState().current, interactive: null };
  const result = activeOwner().context.run(draft, () => {
    const item = createPartDefinition(definition, auditContext);
    if (!plan) {
      return { item, purchaseItem: null, task: null };
    }
    const task = createTask({
      ...plan.task,
      manufacturingDetails: plan.method === "manufacture" && plan.task.manufacturingDetails
        ? { ...plan.task.manufacturingDetails, part: { kind: "part-definition", partDefinitionId: item.id } }
        : null,
        }, auditContext);
    const needsPurchasing = plan.method === "purchase-cots" ||
      (plan.method === "manufacture" && task.manufacturingDetails?.fulfillmentSource === "outsourced");
    const purchaseItem = needsPurchasing ? createPurchaseItem({
      taskId: task.id,
      kind: plan.method === "purchase-cots" ? "cots-goods" : "manufacturing-service",
      partDefinitionId: item.id,
      materialId: item.materialId,
      title: plan.method === "purchase-cots" ? item.name : `${item.name} outsourced fabrication`,
      quantity: plan.method === "purchase-cots" ? 1 : task.manufacturingDetails?.quantity ?? 1,
      quotes: [],
      selectedQuoteId: null,
      approvalStatus: "pending",
      approvedById: null,
      approvedAt: null,
      purchaseOrderNumber: null,
      orderStatus: "not-ordered",
      finalCost: null,
      expectedDeliveryDate: null,
      trackingNumber: null,
      trackingUrl: null,
      orderedAt: null,
      deliveredAt: null,
    }, auditContext) : null;
    return { item, purchaseItem, task };
  });
  replaceCurrentSnapshot(draft.current);
  return result;
}

export function revisionSheet(partId: string) {
  const part = currentSnapshot.partDefinitions.find(row => row.id === partId);
  if (!part) throw Object.assign(new Error("Part definition not found."), { statusCode: 404 });
  const roles = ["student","lead","mentor","admin"];
  const crew = currentSnapshot.members.filter(row => roles.includes(row.role) && [part.seasonId, ...(part.activeSeasonIds ?? [])].some(season => isActiveInSeason(row, season))).map(({ id, name }) => ({ id, name }));
  return { crew, changes: (currentSnapshot.revisionChanges ?? []).filter(row => row.partId === partId) };
}

export function signDisposition(partId: string, command: DispositionCommand, actor: { id: string; name: string }, lead: boolean) {
  const sheet = revisionSheet(partId);
  const records = currentSnapshot.revisionChanges ?? [];
  const fail = (message: string, statusCode = 409): never => { throw Object.assign(new Error(message), {statusCode}); };
  const prior = records.flatMap(change => change.history.map(entry => ({ change, entry }))).find(({entry}) => entry.command.operationId === command.operationId);
  if (prior) {
    if (prior.change.partId === partId && prior.entry.actorId === actor.id && isDeepStrictEqual(prior.entry.command, command)) return;
    return fail("That operation was signed for a different decision.");
  }
  const change = sheet.changes.find(row => row.id === command.changeId);
  if (!change || !change.targets.some(row => row.id === command.targetId)) return fail("The affected item is outside this revision change.",404);
  const state = dispositionState(change.history, command.targetId);
  if (command.previousId !== state.previousId) return fail("This item changed. Refresh before signing.");
  let ownerName: string | null = null;
  if (command.kind === "decide") {
    if (!lead) return fail("A team lead or mentor must decide how to handle this revision.",403);
    if (state.status !== "decision needed" && state.status !== "work assigned") return fail("This item cannot be reassigned at its current stage.");
    const owner = sheet.crew.find(row => row.id === command.ownerId);
    if (command.decision === "accept" ? command.ownerId !== null : !owner) return fail("Assign an active team member to carry out rework or replacement.");
    ownerName = owner?.name ?? null;
  } else if (command.kind === "complete") {
    if (state.status !== "work assigned") return fail("Only an assigned action can be submitted for verification.");
    if (state.ownerId !== actor.id) return fail("The assigned worker must sign completion.",403);
  } else {
    if (state.status !== "verification due") return fail("Record the completed work before verification.");
    if (!lead || actor.id === state.ownerId) return fail("Another team lead or mentor must verify the completed work.",403);
  }
  const entry = { command, actorId: actor.id, actorName: actor.name, at: new Date().toISOString(), ownerName };
  replaceCurrentSnapshot({ ...currentSnapshot, revisionChanges: records.map(row => row.id === change.id ? { ...row, history: [...row.history, entry] } : row) });
}

export function updatePartDefinition(
  partDefinitionId: string,
  input: Partial<PartDefinitionInput>,
) {
  const previousPartDefinition = currentSnapshot.partDefinitions.find(
    (partDefinition) => partDefinition.id === partDefinitionId,
  );
  if (!previousPartDefinition) {
    return null;
  }

  const seasonId = input.seasonId ?? previousPartDefinition.seasonId;
  const activeSeasonIds =
    input.activeSeasonIds === undefined
      ? uniqueIds([...(previousPartDefinition.activeSeasonIds ?? []), seasonId])
      : uniqueIds([...(input.activeSeasonIds ?? []), seasonId]);
  const updatedPartDefinition: PartDefinition = {
    ...previousPartDefinition,
    ...input,
    ...normalizePmCadProvenance({
      ...previousPartDefinition,
      ...input,
      cadEditedAfterImport: markPmCadEditedAfterImport(previousPartDefinition, input),
    }),
    seasonId,
    activeSeasonIds,
    iteration:
      input.iteration === undefined
        ? previousPartDefinition.iteration
        : normalizeIteration(input.iteration),
  };

  const nextSnapshot = {
    ...currentSnapshot,
    partDefinitions: currentSnapshot.partDefinitions.map((partDefinition) =>
      partDefinition.id === partDefinitionId ? updatedPartDefinition : partDefinition,
    ),
  };
  if (updatedPartDefinition.revision !== previousPartDefinition.revision) {
    const inspectedPartInstanceIds = new Set(currentSnapshot.partInstances
      .filter((partInstance) => partInstance.partDefinitionId === partDefinitionId)
      .map((partInstance) => partInstance.id));
    const taskIds = new Set(currentSnapshot.tasks
      .filter((task) => task.partInstanceIds.some((id) => inspectedPartInstanceIds.has(id)))
      .map((task) => task.id));
    const change = captureRevision(currentSnapshot, previousPartDefinition, updatedPartDefinition.revision);
    const next = change ? { ...nextSnapshot, revisionChanges: [...(nextSnapshot.revisionChanges ?? []), change] } : nextSnapshot;
    replaceCurrentSnapshot(markTaskCompletionScopeChanged(next, taskIds));
  } else {
    replaceCurrentSnapshot(nextSnapshot);
  }

  recordAuditAction({
    operation: "update",
    entityType: "part-definition",
    entityId: updatedPartDefinition.id,
    entityLabel: updatedPartDefinition.name,
    detailsJson: getSeasonAuditDetails(previousPartDefinition, updatedPartDefinition),
    changedFields: collectChangedFields(
      previousPartDefinition,
      updatedPartDefinition,
    ),
  });

  return updatedPartDefinition;
}

export function removePartDefinition(partDefinitionId: string) {
  const partDefinition = currentSnapshot.partDefinitions.find(
    (candidate) => candidate.id === partDefinitionId,
  );
  if (!partDefinition) {
    return null;
  }

  if (currentSnapshot.revisionChanges?.some(change => change.partId === partDefinitionId)) {
    throw Object.assign(new Error("Archive this part to retain its revision disposition history."), { statusCode: 409 });
  }
  if (currentSnapshot.tasks.some((task) => task.manufacturingDetails?.part.kind === "part-definition" && task.manufacturingDetails.part.partDefinitionId === partDefinitionId)) {
    throw Object.assign(new Error("This part definition is used by manufacturing work; remove or retarget that work before deletion."), { statusCode: 409 });
  }
  const linkedPurchaseItems = currentSnapshot.purchaseItems.filter((item) => item.partDefinitionId === partDefinitionId);
  if (linkedPurchaseItems.some((item) => (item.receipts ?? []).length > 0)) {
    throw Object.assign(new Error("This part definition is referenced by receipt history and cannot be deleted."), { statusCode: 409 });
  }
  if (linkedPurchaseItems.length > 0) {
    throw Object.assign(new Error("Retarget or remove linked purchases before deleting this part definition."), { statusCode: 409 });
  }

  const removedPartInstanceIds = new Set(
    currentSnapshot.partInstances
      .filter((partInstance) => partInstance.partDefinitionId === partDefinitionId)
      .map((partInstance) => partInstance.id),
  );
  assertPartInstancesHaveNoReceiptHistory(removedPartInstanceIds);

  const nextSnapshot = {
    ...currentSnapshot,
    partDefinitions: currentSnapshot.partDefinitions.filter(
      (candidate) => candidate.id !== partDefinitionId,
    ),
    partInstances: currentSnapshot.partInstances.filter(
      (partInstance) => partInstance.partDefinitionId !== partDefinitionId,
    ),
    tasks: currentSnapshot.tasks.map((task) => {
      const partInstanceIds = task.partInstanceIds.filter(
        (partInstanceId) => !removedPartInstanceIds.has(partInstanceId),
      );
      if (
        partInstanceIds.length === task.partInstanceIds.length
      ) {
        return task;
      }

      return normalizeTaskTargets({
        ...task,
        partInstanceIds,
      });
    }),
    purchaseItems: currentSnapshot.purchaseItems.map((item) =>
      item.partDefinitionId === partDefinitionId
        ? {
            ...item,
            partDefinitionId: null,
          }
        : item,
    ),
  };
  replaceCurrentSnapshot(markChangedTaskCompletionScopes(currentSnapshot, nextSnapshot));

  recordAuditAction({
    operation: "delete",
    entityType: "part-definition",
    entityId: partDefinition.id,
    entityLabel: partDefinition.name,
    detailsJson: getSeasonAuditDetails(partDefinition),
  });

  return partDefinition;
}

export function createMechanism(input: MechanismInput, auditContext: AuditMutationContext = {}) {
  const mechanismIds = new Set(currentSnapshot.mechanisms.map((mechanism) => mechanism.id));
  const mechanism: Mechanism = {
    id: uniqueId(toSlug(input.name) || "mechanism", mechanismIds),
    ...normalizePmCadProvenance(input),
    subsystemId: input.subsystemId,
    name: input.name,
    description: input.description,
    googleSheetsUrl: input.googleSheetsUrl ?? "",
    photoUrl: input.photoUrl ?? "",
    iteration: normalizeIteration(input.iteration),
    isArchived: input.isArchived ?? false,
  };

  const wiringTask = createMechanismWiringTask(mechanism, auditContext);

  const candidate = normalizeSnapshotTaskSerials({
    ...currentSnapshot,
    mechanisms: [...currentSnapshot.mechanisms, mechanism],
    tasks: [...currentSnapshot.tasks, wiringTask],
  });
  assertTaskLinks(wiringTask, false, candidate);

  const audits: Parameters<typeof buildAuditAction>[0][] = [{
    operation: "create",
    entityType: "mechanism",
    entityId: mechanism.id,
    entityLabel: mechanism.name,
    projectId: getSubsystemProjectId(mechanism.subsystemId),
    subsystemId: mechanism.subsystemId,
    ...auditContext,
  }];

  audits.push({
      operation: "create",
      entityType: "task",
      entityId: wiringTask.id,
      entityLabel: wiringTask.title,
      projectId: wiringTask.projectId,
      subsystemId: wiringTask.subsystemIds[0] ?? "",
      taskId: wiringTask.id,
      memberIds: [wiringTask.ownerId, ...wiringTask.assigneeIds, wiringTask.mentorId],
      actorMemberId: wiringTask.ownerId,
      ...auditContext,
  });

  publishAuditedSnapshot(candidate, ...audits);
  return mechanism;
}

export function createPartInstance(input: PartInstanceInput): ReadonlyData<PartInstance> {
  const id = uniqueId(`part-instance-${input.partDefinitionId}`, new Set(currentSnapshot.partInstances.map((part) => part.id)));
  const partInstance: PartInstance = {
    id,
    ...normalizePmCadProvenance(input),
    partDefinitionId: input.partDefinitionId,
    intendedSubsystemId: input.intendedSubsystemId,
    intendedMechanismId: input.intendedMechanismId,
    location: input.location,
    photoUrl: input.photoUrl ?? "",
  };
  replaceCurrentSnapshot({ ...currentSnapshot, partInstances: [...currentSnapshot.partInstances, partInstance] });
  const subsystemId = input.location.kind === "installed" ? input.location.subsystemId : input.intendedSubsystemId;
  recordAuditAction({ operation: "create", entityType: "part-instance", entityId: id,
    entityLabel: currentSnapshot.partDefinitions.find((part) => part.id === input.partDefinitionId)?.name ?? input.partDefinitionId,
    projectId: getSubsystemProjectId(subsystemId), subsystemId: subsystemId ?? undefined });
  return partInstance;
}

export function updatePartInstance(
  partInstanceId: string,
  input: Partial<PartInstanceInput>,
): ReadonlyData<PartInstance> | null {
  const currentPartInstance = currentSnapshot.partInstances.find(
    (partInstance) => partInstance.id === partInstanceId,
  );
  if (!currentPartInstance) {
    return null;
  }

  const updatedPartInstance: PartInstance = {
    ...currentPartInstance,
    ...input,
    ...normalizePmCadProvenance({ ...currentPartInstance, ...input,
      cadEditedAfterImport: markPmCadEditedAfterImport(currentPartInstance, input) }),
  };
  if (currentPartInstance.partDefinitionId !== updatedPartInstance.partDefinitionId) {
    assertPartInstanceDefinitionHasNoReceiptHistory(partInstanceId);
  }
  const nextSnapshot = {
    ...currentSnapshot,
    partInstances: currentSnapshot.partInstances.map((part) => part.id === partInstanceId ? updatedPartInstance : part),
  };
  const taskIds = currentPartInstance.partDefinitionId === updatedPartInstance.partDefinitionId
    ? new Set<string>()
    : new Set(currentSnapshot.tasks.filter((task) => task.partInstanceIds.includes(partInstanceId)).map((task) => task.id));
  replaceCurrentSnapshot(markTaskCompletionScopeChanged(nextSnapshot, taskIds));
  const savedPartInstance = updatedPartInstance;
  {
    const subsystemId = savedPartInstance.location.kind === "installed" ? savedPartInstance.location.subsystemId : savedPartInstance.intendedSubsystemId;
    recordAuditAction({
      operation: "update",
      entityType: "part-instance",
      entityId: savedPartInstance.id,
      entityLabel: currentSnapshot.partDefinitions.find((part) => part.id === savedPartInstance.partDefinitionId)?.name ?? savedPartInstance.partDefinitionId,
      projectIds: uniqueIds([
        getSubsystemProjectId(currentPartInstance.intendedSubsystemId),
        getSubsystemProjectId(subsystemId),
      ]),
      subsystemId: subsystemId ?? undefined,
      changedFields: updatedPartInstance
        ? collectChangedFields(
            currentPartInstance,
            updatedPartInstance,
          )
        : collectProvidedFields(input),
    });
  }

  return savedPartInstance;
}

export function removePartInstance(partInstanceId: string) {
  const partInstance = currentSnapshot.partInstances.find(
    (candidate) => candidate.id === partInstanceId,
  );
  if (!partInstance) {
    return null;
  }
  assertPartInstancesHaveNoReceiptHistory(new Set([partInstanceId]));

  const nextSnapshot = {
    ...currentSnapshot,
    partInstances: currentSnapshot.partInstances.filter(
      (candidate) => candidate.id !== partInstanceId,
    ),
    tasks: currentSnapshot.tasks.map((task) => {
      if (
        !task.partInstanceIds.includes(partInstanceId)
      ) {
        return task;
      }

      const partInstanceIds = task.partInstanceIds.filter(
        (candidate) => candidate !== partInstanceId,
      );
      return normalizeTaskTargets({
        ...task,
        partInstanceIds,
      });
    }),
  };
  replaceCurrentSnapshot(markChangedTaskCompletionScopes(currentSnapshot, nextSnapshot));

  recordAuditAction({
    operation: "delete",
    entityType: "part-instance",
    entityId: partInstance.id,
    entityLabel: currentSnapshot.partDefinitions.find((part) => part.id === partInstance.partDefinitionId)?.name ?? partInstance.partDefinitionId,
    projectId: getSubsystemProjectId(partInstance.intendedSubsystemId),
    subsystemId: partInstance.intendedSubsystemId ?? undefined,
  });

  return partInstance;
}

export function updateMechanism(mechanismId: string, input: Partial<MechanismInput>) {

  const currentMechanism = currentSnapshot.mechanisms.find(
    (mechanism) => mechanism.id === mechanismId,
  );
  if (!currentMechanism) {
    return null;
  }

  const nextSubsystemId = input.subsystemId ?? currentMechanism.subsystemId;
  if (getSubsystemProjectId(nextSubsystemId) !== getSubsystemProjectId(currentMechanism.subsystemId)) {
    throw Object.assign(new Error("Mechanisms cannot move between projects; create a mechanism in the destination project."), { statusCode: 409 });
  }

  const updatedMechanism: Mechanism = {
    ...currentMechanism,
    ...input,
    ...normalizePmCadProvenance({
      ...currentMechanism,
      ...input,
      cadEditedAfterImport: markPmCadEditedAfterImport(currentMechanism, input),
    }),
    googleSheetsUrl:
      input.googleSheetsUrl === undefined
        ? currentMechanism.googleSheetsUrl ?? ""
        : input.googleSheetsUrl,
    iteration:
      input.iteration === undefined
        ? currentMechanism.iteration
        : normalizeIteration(input.iteration),
  };

  const nextSnapshot = {
    ...currentSnapshot,
    mechanisms: currentSnapshot.mechanisms.map((mechanism) =>
      mechanism.id === mechanismId ? updatedMechanism : mechanism,
    ),
    tasks: currentSnapshot.tasks.map((task) => {
      if (!task.mechanismIds.includes(mechanismId)) {
        return task;
      }

      return normalizeTaskTargets({
        ...task,
        subsystemIds: uniqueIds([
          nextSubsystemId,
          ...task.subsystemIds.filter(
            (subsystemId) => subsystemId !== currentMechanism.subsystemId ||
              task.mechanismIds.some((id) => id !== mechanismId && currentSnapshot.mechanisms.some((other) => other.id === id && other.subsystemId === subsystemId)) ||
              task.partInstanceIds.some((id) => currentSnapshot.partInstances.some((part) => part.id === id && partInstanceMechanismId(part) !== mechanismId && partInstanceSubsystemId(part) === subsystemId)),
          ),
        ]),
      });
    }),
    partInstances: currentSnapshot.partInstances.map((partInstance) =>
      partInstanceMechanismId(partInstance) === mechanismId
        ? {
            ...partInstance,
            intendedSubsystemId: nextSubsystemId,
            ...(partInstance.location.kind === "installed" ? { location: { ...partInstance.location, subsystemId: nextSubsystemId } } : {}),
          }
        : partInstance,
    ),
  };
  replaceCurrentSnapshot(markChangedTaskCompletionScopes(currentSnapshot, nextSnapshot));

  recordAuditAction({
    operation: "update",
    entityType: "mechanism",
    entityId: updatedMechanism.id,
    entityLabel: updatedMechanism.name,
    projectIds: uniqueIds([
      getSubsystemProjectId(currentMechanism.subsystemId),
      getSubsystemProjectId(updatedMechanism.subsystemId),
    ]),
    subsystemId: updatedMechanism.subsystemId,
    changedFields: collectChangedFields(
      currentMechanism,
      updatedMechanism,
    ),
  });

  return updatedMechanism;
}

export function removeMechanism(mechanismId: string) {
  const mechanism = currentSnapshot.mechanisms.find(
    (candidate) => candidate.id === mechanismId,
  );
  if (!mechanism) {
    return null;
  }

  const nextSnapshot = {
    ...currentSnapshot,
    mechanisms: currentSnapshot.mechanisms.filter(
      (candidate) => candidate.id !== mechanismId,
    ),
    tasks: currentSnapshot.tasks.map((task) => {
      if (!task.mechanismIds.includes(mechanismId)) {
        return task;
      }

      const mechanismIds = task.mechanismIds.filter(
        (candidate) => candidate !== mechanismId,
      );
      return normalizeTaskTargets({
        ...task,
        mechanismIds,
      });
    }),
    partInstances: currentSnapshot.partInstances.map((partInstance) =>
      partInstanceMechanismId(partInstance) === mechanismId
        ? {
            ...partInstance,
            intendedMechanismId: null,
            ...(partInstance.location.kind === "installed" ? { location: { ...partInstance.location, mechanismId: null } } : {}),
          }
        : partInstance,
    ),
  };
  replaceCurrentSnapshot(markChangedTaskCompletionScopes(currentSnapshot, nextSnapshot));

  recordAuditAction({
    operation: "delete",
    entityType: "mechanism",
    entityId: mechanism.id,
    entityLabel: mechanism.name,
    projectId: getSubsystemProjectId(mechanism.subsystemId),
    subsystemId: mechanism.subsystemId,
  });

  return mechanism;
}

function assertTaskLinks(task: ReadonlyData<Task>, allowArchivedResponsibleGroup = false, snapshot: SnapshotView = getSnapshot()) {
  const message = validateTaskLinks(snapshot, { ...task, allowArchivedResponsibleGroup });
  if (message) throw Object.assign(new Error(message), { statusCode: 400 });
}

export function createTask(input: TaskInput, auditContext: AuditMutationContext = {}): ReadonlyData<Task> {
  if (input.status === "complete") throw Object.assign(new Error("A task cannot be created complete; completion requires existing work, documentation and reviewed QA evidence."), { statusCode: 409 });
  const nextSerialNumber =
    currentSnapshot.tasks.reduce((max, task) => {
      if (task.subsystemIds[0] !== input.subsystemIds[0]) {
        return max;
      }

      const serialNumber = typeof task.serialNumber === "number" ? Math.trunc(task.serialNumber) : 0;
      return Number.isFinite(serialNumber) ? Math.max(max, serialNumber) : max;
    }, 0) + 1;
  const task: Task = {
    id: randomUUID(),
    createdAt: new Date().toISOString(),
    serialNumber: nextSerialNumber,
    projectId: input.projectId,
    workTypeId: input.workTypeId,
    responsibleGroupId: input.responsibleGroupId ?? null,
    requestedById: input.requestedById ?? null,
    scheduleRefs: input.scheduleRefs ?? [],
    manufacturingDetails: input.manufacturingDetails ?? null,
    workstreamIds: input.workstreamIds,
    title: input.title,
    summary: input.summary,
    subsystemIds: input.subsystemIds,
    mechanismIds: input.mechanismIds,
    partInstanceIds: input.partInstanceIds,
    photoUrl: input.photoUrl ?? "",
    ownerId: input.ownerId,
    assigneeIds: input.assigneeIds,
    mentorId: input.mentorId,
    startDate: input.startDate,
    dueDate: input.dueDate,
    priority: input.priority,
    status: input.status,
    checklistItems: input.checklistItems ?? [],

    estimatedHours: input.estimatedHours,
    actualHours: 0,
    requiresDocumentation: input.requiresDocumentation,
  };

  const normalizedTask = normalizeTaskTargets({ ...task, ...normalizeTaskTargetIds(getSnapshot(), task) });
  assertTaskLinks(normalizedTask);

  const nextSnapshot = normalizeSnapshotTaskSerials({
    ...currentSnapshot,
    tasks: [...currentSnapshot.tasks, normalizedTask],
  });

  const savedTask = nextSnapshot.tasks.find((task) => task.id === normalizedTask.id) ?? normalizedTask;

  publishAuditedSnapshot(nextSnapshot, {
    operation: "create",
    entityType: "task",
    entityId: savedTask.id,
    entityLabel: savedTask.title,
    projectId: savedTask.projectId,
    subsystemId: savedTask.subsystemIds[0] ?? "",
    taskId: savedTask.id,
    memberIds: [savedTask.ownerId, ...savedTask.assigneeIds, savedTask.mentorId],
    actorMemberId: savedTask.ownerId,
    ...auditContext,
  });

  return activeSnapshotState().current.tasks.find((record) => record.id === savedTask.id)!;
}

function buildScopeRequirementsForMilestone(input: {
  milestoneId: string;
  projectIds: string[];
}) {
  const requirements: MilestoneRequirement[] = [];
  let sortOrder = 1;

  for (const projectId of uniqueIds(input.projectIds)) {
    requirements.push({
      id: `${input.milestoneId}:scope:project:${projectId}`,
      milestoneId: input.milestoneId,
      targetRefs: [{ kind: "project", id: projectId }],
      conditionType: "custom",
      conditionValue: "in_scope",
      required: true,
      sortOrder: sortOrder++,
      notes: "",
    });
  }

  return requirements;
}

export function createMilestone(input: MilestoneInput) {
  assertCalendarInterval(input.startAt, input.endAt);
  const fallbackSeasonId = currentSnapshot.seasons[0]?.id ?? "default-season";
  const seasonId =
    input.projectIds
      .map((projectId) => findProject(projectId)?.seasonId ?? null)
      .find((candidate): candidate is string => Boolean(candidate)) ??
    fallbackSeasonId;
  const milestone: Milestone = {
    id: randomUUID(),
    seasonId,
    title: input.title,
    type: input.type,
    date: input.date ?? null,
    ...(input.dateLabel ? { dateLabel: input.dateLabel } : {}),
    startAt: input.startAt,
    endAt: input.endAt,
    isExternal: input.isExternal,
    description: input.description,
    projectIds: input.projectIds,
    status: input.status ?? "planned",
    photoUrl: input.photoUrl ?? "",
  };

  replaceCurrentSnapshot({
    ...currentSnapshot,
    milestones: [...currentSnapshot.milestones, milestone],
    milestoneRequirements: [
      ...(currentSnapshot.milestoneRequirements ?? []),
      ...buildScopeRequirementsForMilestone({
        milestoneId: milestone.id,
        projectIds: milestone.projectIds ?? [],
      }),
    ],
  });

  recordAuditAction({
    operation: "create",
    entityType: "milestone",
    entityId: milestone.id,
    entityLabel: milestone.title,
    projectIds: milestone.projectIds,
    detailsJson: getSeasonAuditDetails(milestone),
  });

  return milestone;
}

function nextQaReviewOrder() {
  const retestOrders = [...currentSnapshot.qaFindings, ...currentSnapshot.testFindings].flatMap((finding) => finding.retests ?? []).map((retest) => retest.verificationOrder ?? 0);
  return Math.max(currentSnapshot.qaReviewSequence ?? 0, ...currentSnapshot.tasks.map((task) => task.completionScopeReviewOrder ?? 0), ...currentSnapshot.qaReports.map((report) => report.reviewOrder ?? 0), ...currentSnapshot.testResults.map((result) => result.verificationOrder ?? 0), ...retestOrders) + 1;
}

function currentQaReviewOrder() {
  return nextQaReviewOrder() - 1;
}

function sameTargetSet(left: readonly string[], right: readonly string[]) {
  if (left.length !== right.length) return false;
  const sortedRight = [...right].sort();
  return [...left].sort().every((id, index) => id === sortedRight[index]);
}

function taskCompletionScopeChanged(previous: ReadonlyData<Task>, next: ReadonlyData<Task>) {
  return previous.projectId !== next.projectId || previous.requiresDocumentation !== next.requiresDocumentation ||
    !sameTargetSet(previous.workstreamIds, next.workstreamIds) ||
    !sameTargetSet(previous.subsystemIds, next.subsystemIds) ||
    !sameTargetSet(previous.mechanismIds, next.mechanismIds) ||
    !sameTargetSet(previous.partInstanceIds, next.partInstanceIds);
}

function tasksAffectedByArtifact(artifact: Pick<Artifact, "targetRefs">, snapshot: SnapshotView) {
  return new Set(snapshot.tasks.filter((task) => artifact.targetRefs.some((ref) =>
    ref.kind === "task" ? ref.id === task.id
      : ref.kind === "workstream" ? task.workstreamIds.includes(ref.id)
        : ref.kind === "subsystem" ? task.subsystemIds.includes(ref.id)
          : ref.kind === "mechanism" ? task.mechanismIds.includes(ref.id)
            : ref.kind === "part-instance" ? task.partInstanceIds.includes(ref.id)
              : false,
  )).map((task) => task.id));
}

function markTaskCompletionScopeChanged(snapshot: PlatformSnapshot, taskIds: ReadonlySet<string>): PlatformSnapshot {
  if (taskIds.size === 0) return snapshot;
  const reviewOrder = currentQaReviewOrder();
  const nextSnapshot = {
    ...snapshot,
    tasks: snapshot.tasks.map((task) => taskIds.has(task.id) ? { ...task, completionScopeReviewOrder: reviewOrder } : task),
  };
  for (const task of nextSnapshot.tasks) {
    if (!taskIds.has(task.id) || task.status !== "complete") continue;
    const hasBlockingRisk = snapshot.risks.some((risk) => risk.blocksWork && risk.status !== "resolved" && risk.relatedTargets.some((ref) => ref.kind === "task" && ref.id === task.id));
    if (hasBlockingRisk || getTaskWaitingOnDependencyRecords(task.id, nextSnapshot).length > 0 || !evaluateTaskCompletion(task, nextSnapshot).canFinalize) {
      throw Object.assign(new Error("A completed task cannot retain completion after its evidence scope changes; reopen it and obtain reviewed QA for the updated scope."), { statusCode: 409 });
    }
  }
  return nextSnapshot;
}

function markChangedTaskCompletionScopes(previousSnapshot: SnapshotView, nextSnapshot: PlatformSnapshot): PlatformSnapshot {
  const previousTasks = new Map(previousSnapshot.tasks.map((task) => [task.id, task]));
  const changedTaskIds = new Set(nextSnapshot.tasks.filter((task) => {
    const previous = previousTasks.get(task.id);
    return previous !== undefined && taskCompletionScopeChanged(previous, task);
  }).map((task) => task.id));
  return markTaskCompletionScopeChanged(nextSnapshot, changedTaskIds);
}

function captureInspectedPartInstanceIds(targetRefs: readonly { kind: string; id: string }[]) {
  const ids = new Set<string>();
  const taskIds = new Set<string>();
  const queue = [...targetRefs];
  const visited = new Set<string>();
  while (queue.length) {
    const ref = queue.shift()!;
    const key = `${ref.kind}:${ref.id}`;
    if (visited.has(key)) continue;
    visited.add(key);
    if (ref.kind === "part-definition") currentSnapshot.partInstances.filter((part) => part.partDefinitionId === ref.id).forEach((part) => ids.add(part.id));
    if (ref.kind === "part-instance" && currentSnapshot.partInstances.some((part) => part.id === ref.id)) ids.add(ref.id);
    if (ref.kind === "task") taskIds.add(ref.id);
    if (ref.kind === "qa-request") currentSnapshot.qaRequests?.find((item) => item.id === ref.id)?.targetRefs.forEach((target) => queue.push(target));
    if (ref.kind === "report") currentSnapshot.qaReports.find((item) => item.id === ref.id)?.targetRefs.forEach((target) => queue.push(target));
    if (ref.kind === "test-result") currentSnapshot.testResults.find((item) => item.id === ref.id)?.targetRefs.forEach((target) => queue.push(target));
    if (ref.kind === "qa-finding") currentSnapshot.qaFindings.find((item) => item.id === ref.id)?.targetRefs.forEach((target) => queue.push(target));
    if (ref.kind === "test-finding") currentSnapshot.testFindings.find((item) => item.id === ref.id)?.targetRefs.forEach((target) => queue.push(target));
    if (ref.kind === "artifact") currentSnapshot.artifacts.find((item) => item.id === ref.id)?.targetRefs.forEach((target) => queue.push(target));
    if (ref.kind === "design-iteration") currentSnapshot.designIterations.find((item) => item.id === ref.id)?.targetRefs.forEach((target) => queue.push(target));
    if (ref.kind === "responsible-group") currentSnapshot.tasks.filter((task) => task.responsibleGroupId === ref.id).forEach((task) => taskIds.add(task.id));
    if (["project", "workstream", "subsystem", "mechanism", "part-instance", "milestone"].includes(ref.kind)) {
      for (const task of currentSnapshot.tasks) {
        if (flattenTaskTargets(task).some((target) => target.targetType === ref.kind && target.targetId === ref.id)) taskIds.add(task.id);
      }
    }
  }
  for (const task of currentSnapshot.tasks.filter((item) => taskIds.has(item.id))) task.partInstanceIds.forEach((id) => ids.add(id));
  return [...ids].sort();
}

type QaApproval = { reviewerId: string; reviewedAt: string };

function createQaReportRecord(input: QaReportInput, approval?: QaApproval) {
  const taskId = input.targetRefs.find((ref) => ref.kind === "task")?.id;
  const task = currentSnapshot.tasks.find((candidate) => candidate.id === taskId);
  const reportIds = new Set(currentSnapshot.qaReports.map((report) => report.id));
  const now = new Date().toISOString();
  const reviewOrder = approval ? nextQaReviewOrder() : undefined;
  const report: QaReport = {
    id: uniqueId(toSlug(`${input.targetRefs[0]?.kind ?? "project"}-${input.targetRefs[0]?.id ?? input.projectId} qa`) || "qa-report", reportIds),
    reportType: "qa",
    projectId: input.projectId,
    createdByMemberId: input.createdByMemberId ?? input.requestedById ?? null,
    summary: input.summary?.trim() || input.notes,
    status: approval ? "reviewed" : (input.status === "draft" ? "draft" : "submitted"),
    reviewedById: approval?.reviewerId ?? null,
    createdAt: input.createdAt ?? now,
    targetRefs: input.targetRefs.map((ref) => ({ ...ref })),
    participantIds: input.participantIds,
    result: input.result,
    notes: input.notes,
    photoUrl: input.photoUrl ?? "",
    reviewedAt: approval?.reviewedAt ?? null,
    evidenceNotes: input.evidenceNotes ?? "",
    mentorId: input.mentorId ?? null,
    requestedById: input.requestedById ?? null,
    targetRevisions: captureTargetRevisions(input.targetRefs),
    ...(approval ? { inspectedPartInstanceIds: captureInspectedPartInstanceIds(input.targetRefs), reviewOrder } : {}),
  };

  replaceCurrentSnapshot({
    ...currentSnapshot,
    ...(reviewOrder !== undefined ? { qaReviewSequence: reviewOrder } : {}),
    qaReports: [...currentSnapshot.qaReports, report],
  });

  const reportTask = task;
  recordAuditAction({
    operation: "create",
    entityType: "report",
    entityId: report.id,
    entityLabel: reportTask ? `QA: ${reportTask.title}` : `QA report ${report.id}`,
    projectId: report.projectId,
    subsystemId: reportTask?.subsystemIds[0] ?? null,
    taskId: task?.id ?? null,
    memberIds: report.participantIds,
  });

  return report;
}

export function createQaReport(input: QaReportInput) {
  return createQaReportRecord(input);
}

// Called inside the route's snapshot transaction: the report and its workflow
// effects must become durable together, or none of them may be published.
export function submitQaReport(input: QaReportInput & { followUpTaskTitle?: string }, approval?: QaApproval) {
  const taskIds = uniqueIds(input.targetRefs.filter((ref) => ref.kind === "task").map((ref) => ref.id));
  if (taskIds.length > 1) return { error: "Submit QA for one task at a time." };
  const taskId = input.targetRefs.find((ref) => ref.kind === "task")?.id;
  const task = currentSnapshot.tasks.find((item) => item.id === taskId);
  const requestIds = new Set(input.targetRefs.filter((ref) => ref.kind === "qa-request").map((ref) => ref.id));
  const activeRequest = getQaRequests().find((request) => {
    if (request.status !== "requested" && request.status !== "in-review") return false;
    if (requestIds.size && !requestIds.has(request.id)) return false;
    if (request.projectId && request.projectId !== input.projectId) return false;
    const requestTask = request.targetRefs.find((ref) => ref.kind === "task");
    if (requestTask || taskId) return request.projectId === input.projectId && requestTask?.id === taskId;
    return requestIds.has(request.id) && request.targetRefs.every((ref) =>
      input.targetRefs.some((target) => target.kind === ref.kind && target.id === ref.id));
  });
  if (requestIds.size > 1 || (requestIds.size && !activeRequest)) {
    return { error: "The selected QA request is no longer available for these targets." };
  }
  if (approval && task && input.result === "pass" && (task.status !== "waiting-for-qa" ||
      task.isBlocked || isTaskWaitingOnDependencies(task, currentSnapshot))) {
    return { error: "A pass requires a task waiting for QA with no blocking risks or unfinished dependencies." };
  }
  let report = createQaReportRecord({ ...input, status: approval ? "reviewed" : input.status,
    mentorId: activeRequest?.mentorId ?? task?.mentorId ?? input.mentorId,
    requestedById: activeRequest?.requestedById ?? null }, approval);
  let followUpTaskId: string | null = null;
  let followUpRiskId: string | null = null;
  if (approval && task?.status === "waiting-for-qa") {
    const complete = input.result === "pass" && evaluateTaskCompletion(task, currentSnapshot).canFinalize;
    updateTask(task.id, { status: complete ? "complete" : "in-progress" });
  }
  if (task && approval && input.result !== "pass") {
    const reviewedDate = (approval?.reviewedAt ?? new Date().toISOString()).slice(0, 10);
    const followUpTask = createTask({ ...task,
      title: input.followUpTaskTitle?.trim() || `${input.result === "iteration-worthy" ? "Iterate after QA" : "Fix QA finding"}: ${task.title}`,
      summary: [`Created from QA on "${task.title}".`, `Result: ${input.result}.`, input.notes,
        input.evidenceNotes ? `Evidence: ${input.evidenceNotes}` : ""].filter(Boolean).join("\n"),
      startDate: reviewedDate, dueDate: reviewedDate,
      status: "not-started", priority: input.result === "iteration-worthy" ? "high" : "medium",
      checklistItems: [], estimatedHours: 0,
    });
    followUpTaskId = followUpTask.id;
    if (input.result === "iteration-worthy") createRisk({
      projectId: task.projectId, title: `QA iteration: ${task.title}`,
      detail: "QA identified iteration-worthy follow-up.", severity: "medium", category: "qa",
      status: "open", blocksWork: true, source: { kind: "report", id: report.id },
      relatedTargets: [{ kind: "task", id: task.id }], mitigationTaskId: null,
      ownerGroupId: task.responsibleGroupId,
    });
    if (input.result === "iteration-worthy") {
      const risk = currentSnapshot.risks.find((item) => item.source.kind === "report" && item.source.id === report.id);
      if (risk && followUpTaskId) updateRisk(risk.id, { mitigationTaskId: followUpTaskId });
    }
    if (input.result === "iteration-worthy") {
      followUpRiskId = currentSnapshot.risks.find((risk) => risk.source.kind === "report" && risk.source.id === report.id)?.id ?? null;
    }
  }
  if (followUpTaskId || followUpRiskId) {
    report = { ...report, followUpTaskId, followUpRiskId };
    replaceCurrentSnapshot({
      ...currentSnapshot,
      qaReports: currentSnapshot.qaReports.map((item) => item.id === report.id
        ? report
        : item),
    });
  }
  if (task && input.result !== "pass" && followUpTaskId) {
    const linkedRisk = followUpRiskId ? currentSnapshot.risks.find((item) => item.id === followUpRiskId) : undefined;
    createReportFinding({
      reportId: report.id,
      targetRefs: input.targetRefs.filter((ref) => ref.kind !== "qa-request").map((ref) => ({ ...ref })),
      issueType: input.result === "iteration-worthy" ? "QA iteration required" : "QA corrective action required",
      severity: input.result === "iteration-worthy" ? "medium" : "low",
      notes: input.notes,
      spawnedTaskId: followUpTaskId,
      spawnedIterationId: null,
      spawnedRiskId: linkedRisk?.id ?? null,
    });
  }
  if (approval && activeRequest) replaceCurrentSnapshot({ ...currentSnapshot,
    qaRequests: getQaRequests().map((item) => ({ ...item, targetRefs: item.targetRefs.map((ref) => ({ ...ref })) })).filter((item) => item.id !== activeRequest.id) });
  return { item: report };
}

export function createQaRequest(input: QaRequestInput) {
  const taskIds = uniqueIds((input.targetRefs ?? []).filter((ref) => ref.kind === "task").map((ref) => ref.id));
  if (taskIds.length > 1) throw Object.assign(new Error("Request QA for one task at a time."), { statusCode: 400 });
  const taskId = taskIds[0];
  const task = taskId ? currentSnapshot.tasks.find((candidate) => candidate.id === taskId) : undefined;
  if (taskId && !task) throw Object.assign(new Error("The selected task does not exist."), { statusCode: 404 });
  const mentorId = input.mentorId ?? task?.mentorId ?? null;
  const requestedById = input.requestedById ?? task?.ownerId ?? task?.assigneeIds[0] ?? null;
  let nextTask: Task | undefined;
  if (task) {
    const project = findProject(task.projectId);
    if (!project) throw Object.assign(new Error("The selected task project does not exist."), { statusCode: 400 });
    const mentor = currentSnapshot.members.find((member) => member.id === mentorId);
    if (!mentor || mentor.role !== "mentor" || !isActiveInSeason(mentor, project.seasonId)) {
      throw Object.assign(new Error("Select an active mentor in the task's season."), { statusCode: 400 });
    }
    const actor = currentSnapshot.members.find((member) => member.id === requestedById);
    if (!actor || !isActiveInSeason(actor, project.seasonId) ||
      (!(["lead", "mentor", "admin"].includes(actor.role)) &&
        !(actor.role === "student" && (task.ownerId === actor.id || task.assigneeIds.includes(actor.id))))) {
      throw Object.assign(new Error("Only assigned people, leads, mentors or admins can request task QA."), { statusCode: 403 });
    }
    if (input.projectId !== undefined && input.projectId !== task.projectId) {
      throw Object.assign(new Error("The QA request project must match its task."), { statusCode: 400 });
    }
    const pending = getQaRequests().find((request) => (request.status === "requested" || request.status === "in-review") && request.targetRefs.some((ref) => ref.kind === "task" && ref.id === task.id));
    if (pending) {
      if (task.status === "waiting-for-qa" && pending.mentorId === mentorId) return pending;
      throw Object.assign(new Error("This task already has a pending QA request."), { statusCode: 409 });
    }
    if (task.status !== "in-progress" || task.isBlocked || isTaskWaitingOnDependencies(task, currentSnapshot)) {
      throw Object.assign(new Error("QA requires an in-progress task with no blocking risks or unfinished dependencies."), { statusCode: 409 });
    }
    nextTask = { ...task, mentorId, status: "waiting-for-qa" };
    assertTaskLinks(nextTask, true);
  }
  const request: QaRequest = {
    id: randomUUID(),
    projectId: task?.projectId ?? input.projectId ?? "",
    targetRefs: input.targetRefs?.map((ref) => ({ ...ref })) ?? [],
    subject: input.subject.trim(),
    mentorId,
    requestedById,
    createdAt: new Date().toISOString(),
    status: "requested",
  };
  publishAuditedSnapshot({
    ...currentSnapshot,
    tasks: nextTask ? currentSnapshot.tasks.map((record) => record.id === nextTask.id ? nextTask : record) : currentSnapshot.tasks,
    qaRequests: [request, ...(currentSnapshot.qaRequests ?? [])],
  }, {
    operation: "create", entityType: "qa_request", entityId: request.id, entityLabel: request.subject,
    projectId: request.projectId, subsystemId: task?.subsystemIds[0] ?? null, taskId,
    actorMemberId: requestedById, memberIds: [requestedById, mentorId],
    ...(task && nextTask ? { detailsJson: { taskTransition: { statusBefore: task.status, statusAfter: nextTask.status, mentorIdBefore: task.mentorId, mentorIdAfter: mentorId } } } : {}),
  });
  return request;
}

export function createTestResult(input: TestResultInput) {
  const resultIds = new Set(currentSnapshot.testResults.map((result) => result.id));
  const verificationOrder = nextQaReviewOrder();
  const testResult: TestResult = {
    id: uniqueId(toSlug(input.title) || "test-result", resultIds),
    projectId: input.projectId ?? "",
    targetRefs: input.targetRefs.map((ref) => ({ ...ref })),
    title: input.title,
    status: input.status,
    createdAt: new Date().toISOString(),
    ...(input.observedAt ? { observedAt: input.observedAt } : {}),
    verificationOrder,
    targetRevisions: captureTargetRevisions(input.targetRefs),
    inspectedPartInstanceIds: captureInspectedPartInstanceIds(input.targetRefs),
  };

  replaceCurrentSnapshot({
    ...currentSnapshot,
    qaReviewSequence: verificationOrder,
    testResults: [...currentSnapshot.testResults, testResult],
  });

  recordAuditAction({
    operation: "create",
    entityType: "report",
    entityId: testResult.id,
    entityLabel: testResult.title,
    projectId: testResult.projectId || null,
  });

  return testResult;
}

function captureTargetRevisions(targetRefs: readonly { kind: string; id: string }[]): Record<string, string> {
  const definitions = new Set<string>();
  for (const ref of targetRefs) {
    if (ref.kind === "part-definition") definitions.add(ref.id);
    if (ref.kind === "task") {
      const part = currentSnapshot.tasks.find(item => item.id === ref.id)?.manufacturingDetails?.part;
      if (part?.kind === "part-definition") definitions.add(part.partDefinitionId);
    }
  }
  const inspected = new Set(captureInspectedPartInstanceIds(targetRefs));
  for (const instance of currentSnapshot.partInstances) {
    if (inspected.has(instance.id)) definitions.add(instance.partDefinitionId);
  }
  return Object.fromEntries(currentSnapshot.partDefinitions.filter(part => definitions.has(part.id)).map(part => [part.id, part.revision]));
}

export function recordDriveReview(sourceId: string, command: DriveCommand, actor: {id: string; name: string}) {
  const next = applyDriveEvidence(getSnapshot(), sourceId, command, actor);
  const records = currentSnapshot.driveEvidenceReviews ?? [];
  const prior = records.find(row => row.id === next.id);
  if (prior?.history.length !== next.history.length) replaceCurrentSnapshot({...currentSnapshot,
    driveEvidenceReviews: prior ? records.map(row => row.id === prior.id ? next : row) : [...records,next]});
  return next;
}

export function createReport(input: ReportInput) {
  if (input.reportType === "qa") {
    const report = createQaReport({
      projectId: input.projectId,
      createdByMemberId: input.createdByMemberId,
      targetRefs: input.targetRefs,
      participantIds: uniqueIds(input.participantIds ?? []),
      result:
        input.result === "minor-fix" || input.result === "iteration-worthy"
          ? input.result
          : "pass",
      status: input.status,
      notes: input.notes || input.summary,
      photoUrl: input.photoUrl,
      reviewedAt: input.reviewedAt,
      mentorId: input.mentorId,
      requestedById: input.requestedById,
      reviewedById: input.reviewedById,
    });

    return reportFromQaReport(undefined, report);
  }
  if (input.practiceComparison) {
    const project = currentSnapshot.projects.find(candidate => candidate.id === input.projectId);
    const belongsToPractice = project && input.targetRefs.some(ref => ref.kind === "milestone" &&
      currentSnapshot.milestones.some(event => event.id === ref.id && event.type === "practice" &&
        (event.projectIds.length ? event.projectIds.includes(project.id) : event.seasonId === project.seasonId)));
    if (input.reportType !== "practice" || !belongsToPractice) {
      throw Object.assign(new Error("Configuration comparisons require a practice milestone in the report project."), { statusCode: 400 });
    }
  }
  const report: TeamReport = { ...input, id: uniqueId(toSlug(input.summary) || "team-report", new Set(currentSnapshot.teamReports.map((item) => item.id))) };
  publishAuditedSnapshot({ ...currentSnapshot, teamReports: [...currentSnapshot.teamReports, report] }, {
    operation: "create", entityType: "report", entityId: report.id, entityLabel: report.summary,
    projectId: report.projectId, actorMemberId: report.createdByMemberId ?? report.requestedById,
    memberIds: [...report.participantIds, report.mentorId],
    detailsJson: { reportType: report.reportType, targetRefs: report.targetRefs, status: report.status },
  });
  return report;
}

export function createReportFinding(input: ReportFindingInput) {
  const report = getReports().find((candidate) => candidate.id === input.reportId);
  if (!report) {
    return null;
  }

  const now = new Date().toISOString();
  if (report.reportType !== "qa" || report.status !== "reviewed") return null;
  const task = input.spawnedTaskId ? currentSnapshot.tasks.find((item) => item.id === input.spawnedTaskId) : undefined;
  const targets = new Set(input.targetRefs.map((ref) => `${ref.kind}:${ref.id}`));
  const reportTargets = new Set(report.targetRefs.map((ref) => `${ref.kind}:${ref.id}`));
  const reportTaskIds = new Set(report.targetRefs.filter((ref) => ref.kind === "task").map((ref) => ref.id));
  const taskScopeTargets = new Set(report.targetRefs.filter((ref) => ref.kind !== "task").map((ref) => `${ref.kind}:${ref.id}`));
  for (const reportTaskId of reportTaskIds) {
    const reportTask = currentSnapshot.tasks.find((item) => item.id === reportTaskId);
    if (reportTask) {
      for (const ref of flattenTaskTargets(reportTask)) {
        if (ref.targetType !== "project") taskScopeTargets.add(`${ref.targetType}:${ref.targetId}`);
      }
    }
  }
  const taskMatchesReportScope = (candidate: Task) => reportTaskIds.has(candidate.id) || flattenTaskTargets(candidate).some((ref) =>
    ref.targetType !== "project" && taskScopeTargets.has(`${ref.targetType}:${ref.targetId}`));
  const findingTargetsMatchReport = input.targetRefs.every((ref) => reportTargets.has(`${ref.kind}:${ref.id}`) || taskScopeTargets.has(`${ref.kind}:${ref.id}`) ||
    ref.kind === "task" && currentSnapshot.tasks.some((candidate) => candidate.id === ref.id && candidate.projectId === report.projectId && taskMatchesReportScope(candidate)));
  const spawnedTaskMatchesScope = task && taskMatchesReportScope(task);
  if (!findingTargetsMatchReport) return null;
  if (input.spawnedTaskId && (!task || task.projectId !== report.projectId || !spawnedTaskMatchesScope)) return null;
  const spawnedRisk = input.spawnedRiskId ? currentSnapshot.risks.find((item) => item.id === input.spawnedRiskId) : undefined;
  if (input.spawnedRiskId && (!spawnedRisk || report.followUpRiskId !== spawnedRisk.id || spawnedRisk.projectId !== report.projectId || spawnedRisk.category !== "qa" || spawnedRisk.source.kind !== "report" || spawnedRisk.source.id !== report.id || !spawnedRisk.relatedTargets.some((ref) => targets.has(`${ref.kind}:${ref.id}`)) || spawnedRisk.mitigationTaskId !== (input.spawnedTaskId ?? null))) return null;
  const existingFindings = currentSnapshot.qaFindings;
  const findingIds = new Set(existingFindings.map((finding) => finding.id));
  const fields = {
    id: uniqueId(
      toSlug(input.issueType) || "qa-finding",
      findingIds,
    ),
    targetRefs: input.targetRefs,
    projectId: report.projectId,
    title: input.issueType,
    detail: input.notes,
    severity: input.severity,
    status: "open" as const,
    createdAt: now,
    updatedAt: now,
    reportId: input.reportId,
    correctiveTaskId: input.spawnedTaskId,
    riskId: input.spawnedRiskId,
  };
  const finding: QaFinding = fields;
  replaceCurrentSnapshot({ ...currentSnapshot, qaFindings: [...currentSnapshot.qaFindings, finding] });
  recordAuditAction({
    operation: "create",
    entityType: "report-finding",
    entityId: finding.id,
    entityLabel: finding.title,
    projectId: finding.projectId,
  });

  return reportFindingFromFinding(finding);
}

export function retestQaFinding(input: { findingId: string; sourceType?: "qa" | "test"; operationId?: string; result: "pass" | "fail"; notes: string; evidenceNotes?: string; observedAt?: string; reviewerId: string }) {
  const qaFinding = currentSnapshot.qaFindings.find((item) => item.id === input.findingId);
  const testFinding = currentSnapshot.testFindings.find((item) => item.id === input.findingId);
  if (!input.sourceType && qaFinding && testFinding) return { conflict: "sourceType is required when QA and test findings share an ID." } as const;
  const sourceType = input.sourceType ?? (qaFinding ? "qa" : "test");
  const previous = sourceType === "qa" ? qaFinding : testFinding;
  if (!previous || (sourceType === "qa" && !previous.reportId)) return null;
  const history = previous.retests ?? [];
  if (input.operationId) {
    const prior = history.find((item) => item.operationId === input.operationId && item.reviewedById === input.reviewerId);
    if (prior) {
      const sameObservedAt = prior.observedAt === undefined && input.observedAt === undefined || prior.observedAt !== undefined && input.observedAt !== undefined && Date.parse(prior.observedAt) === Date.parse(input.observedAt);
      const same = prior.result === input.result && prior.notes === input.notes && (prior.evidenceNotes ?? "") === (input.evidenceNotes ?? "") && sameObservedAt;
      if (!same) return { conflict: "operationId was already used with a different retest payload." } as const;
      const finding = reportFindingFromFinding(previous);
      return { ...(finding ?? {}), id: previous.id, sourceType, sourceId: sourceType === "qa" ? previous.reportId : (previous as TestFinding).testResultId, projectId: previous.projectId, targetRefs: previous.targetRefs.map((ref) => ({ ...ref })), title: previous.title, detail: previous.detail, status: previous.status, updatedAt: previous.updatedAt, retests: history };
    }
  }
  const reviewedAt = new Date().toISOString();
  const order = Math.max(0, ...history.map((item) => item.order)) + 1;
  const verificationOrder = nextQaReviewOrder();
  const supersedesId = sourceType === "qa"
    ? previous.reportId!
    : (previous as TestFinding).testResultId;
  const retest = { ...(input.operationId ? { operationId: input.operationId } : {}), sourceType, result: input.result, notes: input.notes,
    ...(input.evidenceNotes ? { evidenceNotes: input.evidenceNotes } : {}),
    ...(input.observedAt ? { observedAt: input.observedAt } : {}), reviewedAt,
    reviewedById: input.reviewerId, order, verificationOrder,
    targetRevisions: captureTargetRevisions(previous.targetRefs),
    inspectedPartInstanceIds: captureInspectedPartInstanceIds(previous.targetRefs), supersedesId };
  const updated = { ...previous, retests: [...history, retest], status: input.result === "pass" ? "resolved" as const : "open" as const, updatedAt: reviewedAt };
  if (sourceType === "qa") replaceCurrentSnapshot({ ...currentSnapshot, qaReviewSequence: verificationOrder, qaFindings: currentSnapshot.qaFindings.map((item) => item.id === updated.id ? updated as QaFinding : item) });
  else replaceCurrentSnapshot({ ...currentSnapshot, qaReviewSequence: verificationOrder, testFindings: currentSnapshot.testFindings.map((item) => item.id === updated.id ? updated as TestFinding : item) });
  const risk = previous.riskId ? currentSnapshot.risks.find((item) => item.id === previous.riskId) : undefined;
  const findingRefs = new Set(previous.targetRefs.map((ref) => `${ref.kind}:${ref.id}`));
  const expectedRiskSourceId = sourceType === "qa" ? previous.reportId : (previous as TestFinding).testResultId;
  const sourceReport = sourceType === "qa" ? currentSnapshot.qaReports.find((item) => item.id === previous.reportId) : undefined;
  const riskBelongsToFinding = Boolean(risk && risk.category === "qa" &&
    (sourceType !== "qa" || sourceReport?.followUpRiskId === risk.id) &&
    ((sourceType === "qa" && risk.source.kind === "report") || (sourceType === "test" && risk.source.kind === "test-result")) && risk.source.id === expectedRiskSourceId &&
    risk.mitigationTaskId === (previous.correctiveTaskId ?? null) && risk.relatedTargets.some((ref) => findingRefs.has(`${ref.kind}:${ref.id}`)) &&
    !currentSnapshot.qaFindings.some((item) => item.riskId === risk.id && !(sourceType === "qa" && item.id === previous.id)) &&
    !currentSnapshot.testFindings.some((item) => item.riskId === risk.id && !(sourceType === "test" && item.id === previous.id)));
  if (riskBelongsToFinding && input.result === "pass" && risk!.status !== "resolved") updateRisk(risk!.id, { status: "resolved", resolvedAt: reviewedAt });
  else if (riskBelongsToFinding && input.result === "fail" && risk!.status === "resolved") updateRisk(risk!.id, { status: "open", resolvedAt: null });
  recordAuditAction({ operation: "update", entityType: `${sourceType}-finding-retest`, entityId: updated.id, entityLabel: updated.title, projectId: updated.projectId, actorMemberId: input.reviewerId, taskId: updated.correctiveTaskId ?? null, changedFields: ["status", "retests"], detailsJson: { result: input.result, order, verificationOrder, reviewedAt, sourceType } });
  const finding = reportFindingFromFinding(updated);
  return {
    ...(finding ?? {}), id: updated.id, sourceType,
    sourceId: sourceType === "qa" ? updated.reportId : (updated as TestFinding).testResultId,
    projectId: updated.projectId, targetRefs: updated.targetRefs.map((ref) => ({ ...ref })),
    title: updated.title, detail: updated.detail, status: updated.status,
    updatedAt: updated.updatedAt, retests: updated.retests,
  };
}

export function createTaskDependency(
  input: TaskDependencyInput,
  auditContext: AuditMutationContext = {},
) {
  const dependencyIds = new Set(currentSnapshot.taskDependencies.map((dependency) => dependency.id));
  const dependency: TaskDependency = {
    ...input,
    id: uniqueId(`${input.taskId}-dependency`, dependencyIds),
    createdAt: new Date().toISOString(),
  };

  const nextSnapshot = { ...currentSnapshot, taskDependencies: [...currentSnapshot.taskDependencies, dependency] };
  assertCompletedTaskDependencyIsSatisfied(dependency, nextSnapshot);

  replaceCurrentSnapshot(nextSnapshot);

  const task = currentSnapshot.tasks.find((candidate) => candidate.id === dependency.taskId);
  recordAuditAction({
    operation: "create",
    entityType: "task-dependency",
    entityId: dependency.id,
    entityLabel: `${dependency.kind}:${dependency.refId}`,
    projectId: task?.projectId ?? null,
    taskId: dependency.taskId,
    subsystemId: task?.subsystemIds[0] ?? null,
    actorMemberId: auditContext.actorMemberId ?? null,
    requestId: auditContext.requestId ?? null,
  });

  return dependency;
}

export function updateTaskDependency(
  dependencyId: string,
  input: Partial<TaskDependencyInput>,
  auditContext: AuditMutationContext = {},
) {
  const originalDependency = currentSnapshot.taskDependencies.find(
    (dependency) => dependency.id === dependencyId,
  );
  if (!originalDependency) {
    return null;
  }
  const savedDependency = {
    ...originalDependency,
    ...input,
  } as TaskDependency;

  const nextSnapshot = {
    ...currentSnapshot,
    taskDependencies: currentSnapshot.taskDependencies.map((dependency) =>
      dependency.id === dependencyId ? savedDependency : dependency,
    ),
  };
  assertCompletedTaskDependencyIsSatisfied(savedDependency, nextSnapshot);

  replaceCurrentSnapshot(nextSnapshot);

  const task = currentSnapshot.tasks.find((candidate) => candidate.id === savedDependency.taskId);
  recordAuditAction({
    operation: "update",
    entityType: "task-dependency",
    entityId: savedDependency.id,
    entityLabel: `${savedDependency.kind}:${savedDependency.refId}`,
    projectId: task?.projectId ?? null,
    taskId: savedDependency.taskId,
    subsystemId: task?.subsystemIds[0] ?? null,
    actorMemberId: auditContext.actorMemberId ?? null,
    requestId: auditContext.requestId ?? null,
    changedFields: collectChangedFields(
      originalDependency,
      savedDependency,
    ),
  });

  return savedDependency;
}

export function removeTaskDependency(
  dependencyId: string,
  auditContext: AuditMutationContext = {},
) {
  const dependency = currentSnapshot.taskDependencies.find(
    (candidate) => candidate.id === dependencyId,
  );
  if (!dependency) {
    return null;
  }

  replaceCurrentSnapshot({
    ...currentSnapshot,
    taskDependencies: currentSnapshot.taskDependencies.filter(
      (candidate) => candidate.id !== dependencyId,
    ),
  });

  const task = currentSnapshot.tasks.find((candidate) => candidate.id === dependency.taskId);
  recordAuditAction({
    operation: "delete",
    entityType: "task-dependency",
    entityId: dependency.id,
    entityLabel: `${dependency.kind}:${dependency.refId}`,
    projectId: task?.projectId ?? null,
    taskId: dependency.taskId,
    subsystemId: task?.subsystemIds[0] ?? null,
    actorMemberId: auditContext.actorMemberId ?? null,
    requestId: auditContext.requestId ?? null,
  });

  return dependency;
}

function assertCompletedTaskDependencyIsSatisfied(dependency: ReadonlyData<TaskDependency>, snapshot: SnapshotView) {
  const task = snapshot.tasks.find((candidate) => candidate.id === dependency.taskId);
  if (task?.status === "complete" && getTaskWaitingOnDependencyRecords(task.id, snapshot).some((waiting) => waiting.id === dependency.id)) {
    throw Object.assign(new Error("A completed task cannot receive an unresolved hard dependency."), { statusCode: 409 });
  }
}

export function updateMilestone(milestoneId: string, input: Partial<MilestoneInput>) {
  const currentMilestone = currentSnapshot.milestones.find((milestone) => milestone.id === milestoneId);
  if (!currentMilestone) {
    return null;
  }

  const publishedForm = currentSnapshot.scoutingForms?.find(f => f.eventId === milestoneId);
  if (publishedForm) {
    const scope=formScope({...getSnapshot(),milestones:currentSnapshot.milestones.map(m=>m.id===milestoneId?{...m,...input}:m)},milestoneId);
    if (scope.teamId!==publishedForm.teamId || scope.seasonId!==publishedForm.seasonId) throw Object.assign(new Error("A published scouting form must remain in its original competition team and season."),{statusCode:409});
  }
  if (currentSnapshot.matchBriefs?.some(row=>row.eventId===milestoneId) && !isRobotCompetition(getSnapshot(),{...currentMilestone,...input})) {
    throw Object.assign(new Error("A signed match brief must remain in its robot competition."),{statusCode:409});
  }
  if (currentSnapshot.allianceSelections?.some(row => row.eventId === milestoneId) && !isRobotCompetition(getSnapshot(), { ...currentMilestone, ...input })) {
    throw Object.assign(new Error("Signed selections must remain in their robot competition."), { statusCode: 409 });
  }
  if (currentSnapshot.pitInterviews?.some(visit => visit.eventId === milestoneId) && !isRobotCompetition(getSnapshot(), { ...currentMilestone, ...input })) {
    throw Object.assign(new Error("Recorded pit visits must remain in a robot competition."), { statusCode: 409 });
  }
  if ((currentSnapshot.pitAssistance?.some(row => row.eventId === milestoneId) || currentSnapshot.matchTurnarounds?.some(row => row.id === milestoneId && row.rounds.length) || currentSnapshot.scoutingSheets?.some(row => row.eventId === milestoneId && row.entries.length > 0)) &&
    !isRobotCompetition(getSnapshot(), { ...currentMilestone, ...input })) {
    throw Object.assign(new Error("An event with signed pit, scouting or inspection records must remain a robot competition."), { statusCode: 409 });
  }
  if (input.type && !isPackingMilestone(input.type) && currentSnapshot.packingManifests?.some(row => row.id === milestoneId && row.lines.length)) {
    throw Object.assign(new Error("An event with a packing manifest must remain a competition, practice or demo."), { statusCode: 409 });
  }
  assertCalendarInterval(input.startAt === undefined ? currentMilestone.startAt : input.startAt, input.endAt === undefined ? currentMilestone.endAt : input.endAt);
  let updatedMilestone: Milestone | null = null;
  const desiredProjectIds = input.projectIds === undefined ? undefined : uniqueIds(input.projectIds);
  const nextProjectIds = desiredProjectIds ?? (currentMilestone.projectIds ?? []);
  const fallbackSeasonId = currentSnapshot.seasons[0]?.id ?? "default-season";
  const nextSeasonId =
    nextProjectIds
      .map((projectId) => findProject(projectId)?.seasonId ?? null)
      .find((candidate): candidate is string => Boolean(candidate)) ??
    currentMilestone.seasonId ??
    fallbackSeasonId;

  updatedMilestone = {
    ...currentMilestone,
    ...input,
    seasonId: nextSeasonId,
    projectIds: nextProjectIds,
    status: input.status ?? currentMilestone.status,
    photoUrl: input.photoUrl === undefined ? currentMilestone.photoUrl : input.photoUrl,
  };

  replaceCurrentSnapshot({
    ...currentSnapshot,
    milestones: currentSnapshot.milestones.map((milestone) =>
      milestone.id === milestoneId ? updatedMilestone! : milestone,
    ),
  });

  if (updatedMilestone) {
    const desiredScopeRequirementIds = new Set(
      buildScopeRequirementsForMilestone({
        milestoneId: updatedMilestone.id,
        projectIds: updatedMilestone.projectIds ?? [],
      }).map((req) => req.id),
    );

    const existing = currentSnapshot.milestoneRequirements ?? [];
    const retained = existing.filter((req) => {
      if (req.milestoneId !== updatedMilestone!.id) {
        return true;
      }

      // Keep non-scope requirements untouched. Scope requirements track milestone project membership.
      if (!req.id.startsWith(`${updatedMilestone!.id}:scope:`)) {
        return true;
      }

      return desiredScopeRequirementIds.has(req.id);
    });

    const retainedIds = new Set(retained.map((req) => req.id));
    const additions = buildScopeRequirementsForMilestone({
      milestoneId: updatedMilestone.id,
      projectIds: updatedMilestone.projectIds ?? [],
    }).filter((req) => !retainedIds.has(req.id));

    replaceCurrentSnapshot({
      ...currentSnapshot,
      milestoneRequirements: [...retained, ...additions],
    });

    recordAuditAction({
      operation: "update",
      entityType: "milestone",
      entityId: updatedMilestone.id,
      entityLabel: updatedMilestone.title,
      projectIds: updatedMilestone.projectIds,
      detailsJson: getSeasonAuditDetails(currentMilestone, updatedMilestone),
      changedFields: collectChangedFields(
        currentMilestone,
        updatedMilestone,
      ),
    });
  }

  return updatedMilestone;
}

export function readSponsorDesk(projectId: string, actorId: string) {
  return sponsorDesk(currentSnapshot, projectId, actorId);
}
export function updateSponsorDesk(projectId: string, request: Parameters<typeof applySponsorCommand>[2], actorId: string, mentor: boolean) {
  const rows = applySponsorCommand(currentSnapshot, projectId, request, actorId, mentor);
  if (rows !== currentSnapshot.sponsorAgreements) replaceCurrentSnapshot({ ...currentSnapshot, sponsorAgreements: rows });
  return readSponsorDesk(projectId, actorId);
}

export function readGrantDesk(projectId: string) {
  return grantDesk(currentSnapshot, projectId);
}

export function updateGrant(projectId: string, input: Parameters<typeof recordGrantCommand>[2], actor: string, canDecide: boolean) {
  const row = recordGrantCommand(currentSnapshot, projectId, input, actor, canDecide);
  const grants = currentSnapshot.grantApplications ?? [];
  if (!grants.includes(row)) replaceCurrentSnapshot({ ...currentSnapshot, grantApplications: [...grants.filter(g => g.id !== row.id), row] });
  return readGrantDesk(projectId);
}

export function readOutreachRegister(projectId: string) {
  return outreachRegister(currentSnapshot, projectId);
}

export function saveOutreachEvidence(projectId: string, id: string, input: Parameters<typeof revisedEvidence>[3]) {
  const row = revisedEvidence(currentSnapshot, projectId, id, input);
  if (!currentSnapshot.outreachEvidence?.includes(row)) {
    replaceCurrentSnapshot({ ...currentSnapshot, outreachEvidence: [...(currentSnapshot.outreachEvidence ?? []).filter(item => item.id !== id), row] });
  }
  return outreachRegister(currentSnapshot, projectId);
}

export function saveAwardPacket(projectId: string, input: Parameters<typeof freezePacket>[2]) {
  const packet = freezePacket(currentSnapshot, projectId, input);
  if (!currentSnapshot.awardPackets?.includes(packet)) {
    replaceCurrentSnapshot({ ...currentSnapshot, awardPackets: [...(currentSnapshot.awardPackets ?? []), packet] });
  }
  return outreachRegister(currentSnapshot, projectId);
}

export function batteryEvents(project: { id: string; seasonId: string }) {
  return currentSnapshot.milestones.filter(event => ["competition", "practice", "demo"].includes(event.type) &&
    (event.projectIds.length ? event.projectIds.includes(project.id) : event.seasonId === project.seasonId))
    .map(({ id, title, status }) => ({ id, title, active: status === "active" }));
}

export function recordBattery(project: { id: string; teamId: string; seasonId: string }, command: BatteryCommand, actor: { id: string; name: string }, canClear: boolean) {
  const current = currentSnapshot.batteryPacks ?? [];
  const next = recordPackCommand(current, project, command, actor, canClear, new Date().toISOString(), batteryEvents(project));
  if (current !== next) replaceCurrentSnapshot({ ...currentSnapshot, batteryPacks: next });
}

export function saveScoutCoverage(eventId: string, command: CoverageChange, actor: { id: string; name: string }) {
  const history = currentSnapshot.scoutCoverage ?? [];
  const next = changeCoverage(history, currentSnapshot.scoutingSheets ?? [], eventId, command, turnaroundCrew(getSnapshot(), eventId), actor, new Date().toISOString());
  if (next !== history) replaceCurrentSnapshot({ ...currentSnapshot, scoutCoverage: next });
}

export function recordObservationReview(eventId: string, command: ReviewCommand, actor: { id: string; name: string }, canManage: boolean) {
  const current = currentSnapshot.observationReviews ?? [];
  const next = applyReview(currentSnapshot.scoutingSheets ?? [], current, eventId, command, actor, turnaroundCrew(getSnapshot(), eventId), canManage);
  if (next !== current) replaceCurrentSnapshot({ ...currentSnapshot, observationReviews: next });
}

export function recordPitInterview(eventId: string, command: InterviewCommand, actor: { id: string; name: string }, canManage: boolean) {
  const visits = currentSnapshot.pitInterviews ?? [];
  const next = applyInterview(visits, currentSnapshot.scoutingSheets ?? [], eventId, command, actor, turnaroundCrew(getSnapshot(), eventId), canManage);
  if (next !== visits) replaceCurrentSnapshot({ ...currentSnapshot, pitInterviews: next });
}

export function recordAllianceSelection(eventId: string, command: SelectionCommand, actor: { id: string; name: string }) {
  const entries = currentSnapshot.allianceSelections ?? [];
  const next = applySelection(entries, eventId, command, actor);
  if (next !== entries) replaceCurrentSnapshot({ ...currentSnapshot, allianceSelections: next });
}

export function recordMatchBrief(eventId: string, command: BriefCommand, actor: { id: string; name: string }, lead: boolean) {
  const rows = currentSnapshot.matchBriefs ?? [];
  const next = applyBrief(rows, eventId, command, actor, lead);
  if (next !== rows) replaceCurrentSnapshot({ ...currentSnapshot, matchBriefs: next });
}

export function publishScoutForm(eventId:string,command:Publication,actor:{id:string;name:string}) {
  const form=applyPublication(getSnapshot(),eventId,command,actor);
  const existing=currentSnapshot.scoutingForms??[];
  if(!existing.some(f=>f.id===form.id))replaceCurrentSnapshot({...currentSnapshot,scoutingForms:[...existing,form]});
}

export function prepareScoutingSheet(eventId: string, token: string, actor: { id: string; name: string }) {
  const sheets = currentSnapshot.scoutingSheets ?? [];
  const id = sheetId(token);
  const prior = sheets.find(sheet => sheet.id === id);
  if (prior) {
    if (prior.eventId === eventId && prior.scoutId === actor.id) return prior.form;
    throw Object.assign(new Error("This sheet was issued for another scout or event."), { statusCode: 409 });
  }
  const published=currentSnapshot.scoutingForms?.filter(f=>f.eventId===eventId).at(-1);
  if (published) {
    const scope=formScope(getSnapshot(),eventId);
    if (scope.teamId!==published.teamId || scope.seasonId!==published.seasonId) throw Object.assign(new Error("Publish a scouting form for the current competition scope before issuing worksheets."),{statusCode:409});
  }
  const form=published && {id:published.id,title:published.title,metrics:published.metrics};
  const sheet = { id, eventId, ...(form?{form}:{}), scoutId: actor.id, scoutName: actor.name, openedAt: new Date().toISOString(), entries: [] };
  replaceCurrentSnapshot({ ...currentSnapshot, scoutingSheets: [...sheets, sheet] });
  return form;
}

export function uploadScoutEntries(eventId: string, input: ScoutImport, actor: { id: string; name: string }) {
  const current = currentSnapshot.scoutingSheets ?? [];
  const result = importScoutEntries(current, eventId, input, actor);
  if (current !== result.sheets) replaceCurrentSnapshot({ ...currentSnapshot, scoutingSheets: result.sheets });
  return result.saved;
}

export function getMatchTurnaround(id: string): Turnaround {
  return currentSnapshot.matchTurnarounds?.find(row => row.id === id) ?? { id, rounds: [] };
}

export function recordTurnaround(id: string, command: Parameters<typeof applyTurnaround>[1], memberId: string) {
  const crew = turnaroundCrew(getSnapshot(), id);
  const actor = crew.find(row => row.id === memberId);
  if (!actor) throw Object.assign(new Error("Sign in as an active crew member for this season."), { statusCode: 403 });
  const current = getMatchTurnaround(id);
  const saved = applyTurnaround(current, command, actor, crew, new Date().toISOString());
  if (saved !== current) replaceCurrentSnapshot({ ...currentSnapshot, matchTurnarounds: [...(currentSnapshot.matchTurnarounds ?? []).filter(row => row.id !== id), saved] });
  return saved;
}

export function getPackingManifest(id: string): PackingManifest {
  const milestone = currentSnapshot.milestones.find(row => row.id === id);
  if (!milestone) {
    throw Object.assign(new Error("Milestone not found."), { statusCode: 404 });
  }
  if (!isPackingMilestone(milestone.type)) throw Object.assign(new Error("Packing manifests require a competition, practice or demo."), { statusCode: 400 });
  return currentSnapshot.packingManifests?.find(manifest => manifest.id === id) ?? { id, revision: 0, lines: [] };
}

export function savePackingManifest(id: string, input: Omit<PackingManifest, "id">) {
  const current = getPackingManifest(id);
  if (input.revision !== current.revision) {
    if (current.revision === input.revision + 1 && JSON.stringify(current.lines) === JSON.stringify(input.lines)) return current;
    throw Object.assign(new Error("Another team member updated this manifest. Reload the saved counts before editing."), { statusCode: 409 });
  }
  if (!preservesPackedItems(current.lines, input.lines)) {
    throw Object.assign(new Error("Correct and save the packed counts before renaming, moving or removing a packed line."), { statusCode: 409 });
  }
  const saved = { id, revision: current.revision + 1, lines: input.lines };
  replaceCurrentSnapshot({ ...currentSnapshot, packingManifests: [...(currentSnapshot.packingManifests ?? []).filter(row => row.id !== id), saved] });
  return saved;
}

export function recordStudentHandoff(seasonId: string, command: SuccessionCommand, actor: { id: string; name: string }, manager: boolean) {
  const saved = applySuccession(getSnapshot(), seasonId, command, actor, manager);
  const rows = currentSnapshot.studentHandoffs ?? [];
  const prior = rows.find(row => row.id === saved.id);
  if (!prior || prior.history.length !== saved.history.length) {
    replaceCurrentSnapshot({ ...currentSnapshot, studentHandoffs: prior ? rows.map(row => row.id === saved.id ? saved : row) : [...rows,saved] });
  }
  return saved;
}

export function recordPitAssistance(eventId: string, command: AssistanceCommand, actor: { id: string; name: string }, coordinator: boolean) {
  const records = currentSnapshot.pitAssistance ?? [];
  const updated = applyAssistance(records, eventId, command, actor, coordinator);
  const previous = records.find(row => row.id === updated.id);
  if (previous !== updated) replaceCurrentSnapshot({ ...currentSnapshot, pitAssistance: previous
    ? records.map(row => row.id === updated.id ? updated : row) : [...records, updated] });
  return updated;
}

export function removeMilestone(milestoneId: string) {
  if (currentSnapshot.matchTurnarounds?.some(row => row.id === milestoneId && row.rounds.length > 0)) {
    throw Object.assign(new Error("This competition has signed match turnaround records."), { statusCode: 409 });
  }
  if (currentSnapshot.pitAssistance?.some(row => row.eventId === milestoneId)) {
    throw Object.assign(new Error("This event has signed pit assistance records."), { statusCode: 409 });
  }
  if (currentSnapshot.pitInterviews?.some(row => row.eventId === milestoneId)) throw Object.assign(new Error("This competition has recorded pit visits."), { statusCode: 409 });
  if (currentSnapshot.allianceSelections?.some(row => row.eventId === milestoneId)) throw Object.assign(new Error("This competition has alliance selection decisions."), { statusCode: 409 });
  if (currentSnapshot.matchBriefs?.some(row => row.eventId === milestoneId)) throw Object.assign(new Error("This competition has signed match briefs."), { statusCode: 409 });
  if (currentSnapshot.scoutingForms?.some(f=>f.eventId===milestoneId)) throw Object.assign(new Error("This event owns published scouting forms."),{statusCode:409});
  if (currentSnapshot.scoutingSheets?.some(sheet => sheet.eventId === milestoneId && sheet.entries.length > 0)) {
    throw Object.assign(new Error("This event has received scouting observations."), { statusCode: 409 });
  }
  if (currentSnapshot.eventSpares?.some(row => row.eventId === milestoneId && row.expiresOn >= new Date().toISOString().slice(0, 10) && remainingSpare(row) > 0)) {
    throw Object.assign(new Error("Release the event’s active spare reservations before deleting it."), { statusCode: 409 });
  }
  const milestone = currentSnapshot.milestones.find((candidate) => candidate.id === milestoneId);
  if (!milestone) {
    return null;
  }

  replaceCurrentSnapshot({
    ...currentSnapshot,
    milestones: currentSnapshot.milestones.filter((candidate) => candidate.id !== milestoneId),
    outreachEvidence: currentSnapshot.outreachEvidence?.filter(row => row.id !== milestoneId),
    scoutCoverage: currentSnapshot.scoutCoverage?.filter(change => change.eventId !== milestoneId),
    scoutingSheets: currentSnapshot.scoutingSheets?.filter(sheet => sheet.eventId !== milestoneId),
    matchTurnarounds: currentSnapshot.matchTurnarounds?.filter(row => row.id !== milestoneId),
    packingManifests: currentSnapshot.packingManifests?.filter(row => row.id !== milestoneId),
    milestoneRequirements: (currentSnapshot.milestoneRequirements ?? []).filter(
      (requirement) => requirement.milestoneId !== milestoneId,
    ),
    testResults: currentSnapshot.testResults.filter((result) => !result.targetRefs.some((ref) => ref.kind === "milestone" && ref.id === milestoneId)),
    tasks: currentSnapshot.tasks.map((task) => ({
      ...task,
      scheduleRefs: task.scheduleRefs.filter((ref) => ref.kind !== "milestone" || ref.id !== milestoneId),
    })),
  });

  recordAuditAction({
    operation: "delete",
    entityType: "milestone",
    entityId: milestone.id,
    entityLabel: milestone.title,
    projectIds: milestone.projectIds,
    detailsJson: getSeasonAuditDetails(milestone),
  });

  return milestone;
}

export function createMeeting(input: MeetingInput) {
  assertCalendarInterval(input.startAt, input.endAt);
  const meetingIds = new Set(currentSnapshot.meetings.map((meeting) => meeting.id));
  const projectIds = uniqueIds(input.projectIds ?? []);
  const fallbackSeasonId = currentSnapshot.seasons[0]?.id ?? "default-season";
  const seasonId =
    input.seasonId ??
    projectIds
      .map((projectId) => findProject(projectId)?.seasonId ?? null)
      .find((candidate): candidate is string => Boolean(candidate)) ??
    fallbackSeasonId;
  const meeting = normalizeMeetingSchedule(
    {
      id: uniqueId(toSlug(`${input.title} ${input.date ?? input.startAt?.slice(0, 10) ?? "undated"}`) || "meeting", meetingIds),
      title: input.title,
      meetingType: input.meetingType ?? "general",
      seasonId,
      projectIds,
      date: input.date,
      ...(input.dateLabel ? { dateLabel: input.dateLabel } : {}),
      startAt: input.startAt,
      endAt: input.endAt ?? null,
      location: input.location ?? "",
      description: input.description ?? "",
      rsvpsYes: 0,
      rsvpsMaybe: 0,
      openSignIns: 0,
    },
    fallbackSeasonId,
  );

  replaceCurrentSnapshot({
    ...currentSnapshot,
    meetings: [...currentSnapshot.meetings, meeting],
  });

  recordAuditAction({
    operation: "create",
    entityType: "meeting",
    entityId: meeting.id,
    entityLabel: meeting.title,
    projectIds: meeting.projectIds,
    detailsJson: getSeasonAuditDetails(meeting),
  });

  return meeting;
}

export function updateMeeting(meetingId: string, input: Partial<MeetingInput>) {
  const currentMeeting = currentSnapshot.meetings.find((meeting) => meeting.id === meetingId);
  if (!currentMeeting) {
    return null;
  }

  const projectIds = input.projectIds === undefined ? currentMeeting.projectIds ?? [] : uniqueIds(input.projectIds);
  const fallbackSeasonId = currentSnapshot.seasons[0]?.id ?? "default-season";
  const seasonId =
    input.seasonId ??
    projectIds
      .map((projectId) => findProject(projectId)?.seasonId ?? null)
      .find((candidate): candidate is string => Boolean(candidate)) ??
    currentMeeting.seasonId ??
    fallbackSeasonId;
  const startAt = input.startAt === undefined ? currentMeeting.startAt : input.startAt;
  assertCalendarInterval(startAt, input.endAt === undefined ? currentMeeting.endAt : input.endAt);
  const updatedMeeting = normalizeMeetingSchedule(
    {
      ...currentMeeting,
      ...input,
      seasonId,
      projectIds,
      date: input.date === undefined ? currentMeeting.date : input.date,
      dateLabel: input.dateLabel === undefined ? currentMeeting.dateLabel : input.dateLabel,
      startAt,
      endAt:
        input.endAt === undefined
          ? currentMeeting.endAt ?? null
          : input.endAt,
      location: input.location === undefined ? currentMeeting.location ?? "" : input.location,
      description:
        input.description === undefined ? currentMeeting.description ?? "" : input.description,
    },
    fallbackSeasonId,
  );

  replaceCurrentSnapshot({
    ...currentSnapshot,
    meetings: currentSnapshot.meetings.map((meeting) =>
      meeting.id === meetingId ? updatedMeeting : meeting,
    ),
  });

  recordAuditAction({
    operation: "update",
    entityType: "meeting",
    entityId: updatedMeeting.id,
    entityLabel: updatedMeeting.title,
    projectIds: updatedMeeting.projectIds,
    detailsJson: getSeasonAuditDetails(currentMeeting, updatedMeeting),
    changedFields: collectChangedFields(currentMeeting, updatedMeeting),
  });

  return updatedMeeting;
}

export function removeMeeting(meetingId: string) {
  const meeting = currentSnapshot.meetings.find((candidate) => candidate.id === meetingId);
  if (!meeting) {
    return null;
  }

  replaceCurrentSnapshot({
    ...currentSnapshot,
    meetings: currentSnapshot.meetings.filter((candidate) => candidate.id !== meetingId),
  });

  recordAuditAction({
    operation: "delete",
    entityType: "meeting",
    entityId: meeting.id,
    entityLabel: meeting.title,
    projectIds: meeting.projectIds ?? [],
    detailsJson: getSeasonAuditDetails(meeting),
  });

  return meeting;
}

function workLogPayloadHash(input: ReadonlyData<WorkLogInput>) {
  const fields = [input.taskId, input.date, input.hours, [...new Set(input.participantIds)].sort(),
    input.notes.trim(), input.photoUrl ?? "", input.sourceReference ?? null, input.dateBasis ?? null];
  return createHash("sha256").update(JSON.stringify(fields)).digest("hex");
}

// A receipt survives edits and deletion. Return the current record (or null) so a
// delayed retry cannot overwrite later work or re-create a deleted entry.
export function replayWorkLogSubmission(actorId: string, submissionId: string, input: WorkLogInput) {
  const receipt = currentSnapshot.workLogSubmissions?.find((row) => row.id === submissionId && row.actorId === actorId);
  if (!receipt) return undefined;
  if (receipt.payloadHash !== workLogPayloadHash(input)) {
    throw Object.assign(new Error("Submission ID already belongs to another work log payload."), { statusCode: 409 });
  }
  return currentSnapshot.workLogs.find((log) => log.submissionId === submissionId && log.createdById === actorId) ?? null;
}

export function createWorkLog(
  input: WorkLogInput,
  auditContext: AuditMutationContext = {},
) {
  const workLog: WorkLog = {
    id: nextWorkLogId(),
    ...(input.submissionId ? { submissionId: input.submissionId } : {}),
    taskId: input.taskId,
    date: input.date,
    hours: input.hours,
    participantIds: input.participantIds,
    notes: input.notes,
    recordType: input.recordType ?? "recorded",
    ...(input.dateBasis ? { dateBasis: input.dateBasis } : {}),
    ...(input.sourceReference ? { sourceReference: input.sourceReference } : {}),
    photoUrl: input.photoUrl ?? "",
    createdById: input.createdById ?? null,
  };

  replaceCurrentSnapshot({
    ...currentSnapshot,
    workLogs: [...currentSnapshot.workLogs, workLog],
    ...(workLog.submissionId && workLog.createdById ? {
      workLogSubmissions: [...(currentSnapshot.workLogSubmissions ?? []), {
        id: workLog.submissionId, actorId: workLog.createdById, payloadHash: workLogPayloadHash(workLog),
      }],
    } : {}),
  });

  const task = currentSnapshot.tasks.find((candidate) => candidate.id === workLog.taskId);
  recordAuditAction({
    operation: "create",
    entityType: "worklog",
    entityId: workLog.id,
    entityLabel: task ? task.title : workLog.taskId,
    projectId: task?.projectId ?? null,
    taskId: workLog.taskId,
    subsystemId: task?.subsystemIds[0] ?? null,
    memberIds: workLog.participantIds,
    actorMemberId: auditContext.actorMemberId ?? workLog.createdById,
    requestId: auditContext.requestId ?? null,
  });

  return workLog;
}

export function reconstructMissingWorkLogCoverage(auditContext: AuditMutationContext = {}) {
  const existingTaskIds = new Set(currentSnapshot.workLogs.map((workLog) => workLog.taskId));
  const meetingsById = new Map(currentSnapshot.meetings.map((meeting) => [meeting.id, meeting] as const));
  const missingTasks = currentSnapshot.tasks.filter((task) => !existingTaskIds.has(task.id));
  const workLogs = missingTasks.map((task): WorkLog => {
    const linkedMeeting = (task.scheduleRefs ?? [])
      .map((reference) => reference.kind === "meeting" ? meetingsById.get(reference.id) : undefined)
      .find((meeting) => Boolean(meeting?.date));
    const createdAtDate = task.createdAt?.slice(0, 10);
    const date = task.startDate ?? task.dueDate ?? linkedMeeting?.date ?? createdAtDate ?? null;
    const dateBasis = task.startDate
      ? "planned-start"
      : task.dueDate
        ? "planned-due"
        : linkedMeeting?.date
          ? "meeting-date"
          : createdAtDate
            ? "created-at"
            : "unknown";
    const dateNote = dateBasis === "planned-start"
      ? "copied from the planned task start date"
      : dateBasis === "planned-due"
        ? "copied from the planned task due date"
        : dateBasis === "meeting-date"
          ? "copied from a linked meeting date"
          : dateBasis === "created-at"
            ? "copied from the task creation date"
            : "unavailable in the source data";
    return {
      id: `log-reconstructed-${task.id}`,
      taskId: task.id,
      date,
      hours: null,
      participantIds: [],
      notes: `RECONSTRUCTED COVERAGE MARKER: not evidence of work. No completion source, participant attribution, or duration is recorded for this task. The displayed date was ${dateNote}; it is not an observed work date. Replace this marker only with source-backed work evidence.`,
      recordType: "reconstructed",
      dateBasis,
      createdById: null,
    };
  });

  if (workLogs.length === 0) return { created: 0, workLogs: [] as WorkLog[] };

  const actions = workLogs.map((workLog) => {
    const task = currentSnapshot.tasks.find((candidate) => candidate.id === workLog.taskId);
    return {
      operation: "create" as const,
      entityType: "worklog" as const,
      entityId: workLog.id,
      entityLabel: task?.title ?? workLog.taskId,
      projectId: task?.projectId ?? null,
      taskId: task?.id ?? null,
      subsystemId: task?.subsystemIds[0] ?? null,
      actorMemberId: auditContext.actorMemberId ?? null,
      requestId: auditContext.requestId ?? null,
      detailsJson: { recordType: "reconstructed", dateBasis: workLog.dateBasis, hours: null, participantIds: [] },
    };
  });
  publishAuditedSnapshot({ ...currentSnapshot, workLogs: [...currentSnapshot.workLogs, ...workLogs] }, ...actions);
  return { created: workLogs.length, workLogs };
}

export function recordRetrospective(projectId: string, command: RetroCommand, actor: {id:string; name:string}, lead:boolean) {
  const record = applyRetrospective(getSnapshot(), projectId, command, actor, lead);
  const all = currentSnapshot.retrospectiveActions ?? [];
  const previous = all.find(row => row.id === record.id);
  if (previous?.history.length !== record.history.length) replaceCurrentSnapshot({ ...currentSnapshot,
    retrospectiveActions: previous ? all.map(row => row.id === record.id ? record : row) : [...all,record] });
  return record;
}

export function updateWorkLog(
  workLogId: string,
  input: Partial<WorkLogInput>,
  auditContext: AuditMutationContext = {},
) {
  const previousWorkLog = currentSnapshot.workLogs.find((workLog) => workLog.id === workLogId);
  if (!previousWorkLog) {
    return null;
  }

  const updatedWorkLog: WorkLog = {
    ...previousWorkLog,
    ...input,
  };

  const nextWorkLogs = currentSnapshot.workLogs.map((workLog) =>
    workLog.id === workLogId ? updatedWorkLog : workLog,
  );
  if (updatedWorkLog.taskId !== previousWorkLog.taskId) {
    assertCompletedTaskRetainsWorkLog(previousWorkLog.taskId, nextWorkLogs);
    assertCompletedTaskRetainsWorkLog(updatedWorkLog.taskId, nextWorkLogs);
  }

  replaceCurrentSnapshot({
    ...currentSnapshot,
    workLogs: nextWorkLogs,
  });

  const task = currentSnapshot.tasks.find((candidate) => candidate.id === updatedWorkLog.taskId);
  recordAuditAction({
    operation: "update",
    entityType: "worklog",
    entityId: updatedWorkLog.id,
    entityLabel: task ? task.title : updatedWorkLog.taskId,
    projectId: task?.projectId ?? null,
    taskId: updatedWorkLog.taskId,
    subsystemId: task?.subsystemIds[0] ?? null,
    memberIds: updatedWorkLog.participantIds,
    actorMemberId: auditContext.actorMemberId ?? updatedWorkLog.createdById,
    requestId: auditContext.requestId ?? null,
    changedFields: collectChangedFields(
      previousWorkLog,
      updatedWorkLog,
    ),
  });

  return updatedWorkLog;
}

export function removeWorkLog(
  workLogId: string,
  auditContext: AuditMutationContext = {},
) {
  const workLog = currentSnapshot.workLogs.find(
    (candidate) => candidate.id === workLogId,
  );
  if (!workLog) {
    return null;
  }

  const nextWorkLogs = currentSnapshot.workLogs.filter((candidate) => candidate.id !== workLogId);
  assertCompletedTaskRetainsWorkLog(workLog.taskId, nextWorkLogs);

  replaceCurrentSnapshot({
    ...currentSnapshot,
    workLogs: nextWorkLogs,
  });

  const task = currentSnapshot.tasks.find((candidate) => candidate.id === workLog.taskId);
  recordAuditAction({
    operation: "delete",
    entityType: "worklog",
    entityId: workLog.id,
    entityLabel: task ? task.title : workLog.taskId,
    projectId: task?.projectId ?? null,
    taskId: workLog.taskId,
    subsystemId: task?.subsystemIds[0] ?? null,
    memberIds: workLog.participantIds,
    actorMemberId: auditContext.actorMemberId ?? workLog.createdById,
    requestId: auditContext.requestId ?? null,
  });

  return workLog;
}

function assertCompletedTaskRetainsWorkLog(taskId: string, workLogs: readonly WorkLog[]) {
  const task = currentSnapshot.tasks.find((candidate) => candidate.id === taskId);
  if (task?.status === "complete" && evaluateTaskCompletion(task, { ...currentSnapshot, workLogs }).workLogCount === 0) {
    throw Object.assign(new Error("A completed task must retain at least one work log."), { statusCode: 409 });
  }
}

export function fabricationSheet(taskId: string) {
  const history = (currentSnapshot.fabricationReleases ?? []).filter(row => row.taskId === taskId);
  const orders = currentSnapshot.purchaseItems.filter(item => item.taskId === taskId && item.kind === "manufacturing-service");
  const receipts = orders.flatMap(order => (order.receipts ?? []).map(receipt => {
    const inspected = history.reduce((n, entry) => {
      const cmd = entry.command;
      return cmd.kind === "inspect" && cmd.receipt?.purchaseId === order.id && cmd.receipt.receiptId === receipt.id ? n + cmd.accepted + cmd.rejected : n;
    }, 0);
    return { purchaseId: order.id, receiptId: receipt.id, label: order.title, receivedAt: receipt.receivedAt, available: receipt.quantity - inspected };
  }));
  const drawing = drawingBasis(currentSnapshot, taskId);
  const lots = fabricationLots(history);
  const priorOutstanding = lots.slice(0, -1).reduce((sum, lot) => sum + lot.allocated - lot.accepted - lot.rejected, 0);
  const accepted = lots.reduce((sum, lot) => sum + lot.accepted, 0);
  const maximumNew = (drawing.packet?.quantity ?? 0) - accepted - priorOutstanding;
  return { ...drawing, history, lots, maximumNew,
    needsReceipt: orders.some(item => item.orderStatus !== "cancelled" || item.receipts?.length), receipts };

}

export function recordFabricationRelease(taskId: string, command: FabricationCommand, actor: { id: string; name: string }) {
  const records = currentSnapshot.fabricationReleases ?? [];
  const conflict = (message: string): never => { throw Object.assign(new Error(message), { statusCode: 409 }); };
  const replay = records.find(row => row.id === command.operationId);
  if (replay) {
    if (replay.taskId === taskId && replay.actorId === actor.id && isDeepStrictEqual(replay.command, command)) return replay;
    return conflict("This operation ID was used for a different fabrication change.");
  }
  const { history, lots, issue, basis, packet, needsReceipt, receipts, maximumNew } = fabricationSheet(taskId);
  if ((history.at(-1)?.id ?? null) !== command.previousId) return conflict("The release history changed. Refresh before signing.");
  const row: ReleaseEntry = { id: command.operationId, taskId, command, actorId: actor.id, actorName: actor.name, at: new Date().toISOString(), packet: null, allocated: null };
  const remaining = (lot: (typeof lots)[number]) => lot.allocated - lot.accepted - lot.rejected;
  if (command.kind === "issue") {
    if (!packet || issue || command.basis !== basis) return conflict(issue ?? "The part, drawing or requested quantity changed. Refresh before release.");
    if (Object.keys(command.fileHashes).length !== packet.files.length || packet.files.some(file => !command.fileHashes[file.id])) return conflict("Provide the SHA-256 of every drawing in this packet.");
    const prior = lots.at(-1);
    if (command.keepUnderPriorRevision > (prior ? remaining(prior) : 0)) return conflict("The quantity retained under the prior revision exceeds its uninspected balance.");
    if (command.keepUnderPriorRevision && !prior?.acknowledged) return conflict("Record the fabricator’s acknowledgement before retaining work under the prior drawing.");
    const allocate = maximumNew - command.keepUnderPriorRevision;
    if (allocate <= 0) return conflict("The accepted and retained pieces already cover the requested quantity.");
    row.allocated = allocate; row.packet = packet;
  } else {
    const lot = lots.find(item => item.id === command.releaseId);
    if (!lot || remaining(lot) <= 0) return conflict("No outstanding pieces remain on this release.");
    if (command.kind === "acknowledge" && lot.acknowledged) return conflict("The fabricator’s acknowledgement was already recorded.");
    if (command.kind === "inspect" && (needsReceipt || command.receipt)) {
      const receipt = receipts.find(item => item.receiptId === command.receipt?.receiptId && item.purchaseId === command.receipt.purchaseId);
      if (!receipt || command.accepted + command.rejected > receipt.available) return conflict("Choose a receipt for this manufacturing service with enough uninspected pieces.");
    }
    if (command.kind === "inspect" && (!lot.acknowledged || command.accepted + command.rejected > remaining(lot))) return conflict("Inspect only acknowledged, outstanding pieces from this revision.");
  }
  if (!releaseEntry.safeParse(row).success) return conflict("The job or drawing fields cannot be stored in a signed packet. Check the job and its linked files.");
  replaceCurrentSnapshot({ ...currentSnapshot, fabricationReleases: [...records, row] });
  return row;
}

function assertNoActiveShopAppointments(taskIds: ReadonlySet<string>) {
  if (currentSnapshot.shopAppointments?.some(slot => taskIds.has(slot.taskId) && !slot.withdrawal && Date.parse(slot.booked.end) > Date.now())) {
    throw Object.assign(new Error("Withdraw the task’s active shop appointments first."), { statusCode: 409 });
  }
}

export function shopAppointmentSheet(taskId: string) {
  const task = currentSnapshot.tasks.find(item => item.id === taskId);
  if (!task) throw Object.assign(new Error("Task not found."), { statusCode: 404 });
  const { pairing, issue } = appointmentPairing(currentSnapshot, taskId);
  const now = Date.now();
  const rows = currentSnapshot.shopAppointments ?? [];
  const appointments = rows.filter(slot => slot.taskId === taskId || (!slot.withdrawal && Date.parse(slot.booked.end) > now &&
    pairing && sharesShopResource(slot, pairing.machineId, [pairing.operatorId, pairing.supervisorId ?? ""])));
  return { task, pairing, issue, appointments };
}

export function changeShopAppointment(taskId: string, command: ShopCommand, actor: { id: string; name: string; role: string }, elevated: boolean) {
  const { task, pairing, issue, appointments } = shopAppointmentSheet(taskId);
  const records = currentSnapshot.shopAppointments ?? [];
  const prior = records.find(row => row.id === command.operationId || row.withdrawal?.operationId === command.operationId);
  const conflict = (message: string): never => { throw Object.assign(new Error(message), { statusCode: 409 }); };
  if (prior) {
    if (command.kind === "book" && prior.taskId === taskId && prior.actorId === actor.id && isDeepStrictEqual(prior.booked, command)) return;
    if (command.kind === "withdraw" && prior.taskId === taskId && prior.withdrawal?.actorId === actor.id && prior.withdrawal.appointmentId === command.appointmentId && prior.withdrawal.reason === command.reason) return;
    return conflict("This operation already belongs to another shop appointment change.");
  }
  const at = new Date().toISOString();
  const signature = { actorId: actor.id, actorName: actor.name, at };
  if (command.kind === "withdraw") {
    const row = records.find(slot => slot.taskId === taskId && slot.id === command.appointmentId);
    if (!row) throw Object.assign(new Error("Appointment not found."), { statusCode: 404 });
    if (!elevated && ![row.actorId, row.mentorId, row.operatorId].includes(actor.id)) throw Object.assign(new Error("Only an appointment participant or mentor can withdraw it."), { statusCode: 403 });
    if (row.withdrawal || Date.parse(row.booked.end) <= Date.now()) return conflict("This appointment has ended or was withdrawn.");
    replaceCurrentSnapshot({ ...currentSnapshot, shopAppointments: records.map(slot => slot === row ? { ...row, withdrawal: { ...command, ...signature } } : slot) });
    return;
  }
  if (issue || !pairing?.supervisorId || !pairing.supervisorName || pairing.id !== command.pairingId) return conflict(issue ?? "The signed pairing changed. Refresh before booking.");
  if (!elevated && ![pairing.operatorId, pairing.supervisorId].includes(actor.id)) throw Object.assign(new Error("Only a paired participant or mentor can book this task."), { statusCode: 403 });
  const start = Date.parse(command.start);
  const end = Date.parse(command.end);
  if (start <= Date.now() || end <= start) return conflict("Choose a future start and an end after the start.");
  const occupied = appointments.find(slot => !slot.withdrawal && Date.parse(slot.booked.start) < end && start < Date.parse(slot.booked.end) &&
    sharesShopResource(slot, pairing.machineId, [pairing.operatorId, pairing.supervisorId!]));
  if (occupied) return conflict("The machine, operator or mentor overlaps " + occupied.taskTitle + ". Choose another interval.");
  const booked: Appointment = { id: command.operationId, taskId, taskTitle: task.title, machineId: pairing.machineId, machineName: pairing.machineName,
    operatorId: pairing.operatorId, operatorName: pairing.operatorName, mentorId: pairing.supervisorId, mentorName: pairing.supervisorName, booked: command, withdrawal: null, ...signature };
  replaceCurrentSnapshot({ ...currentSnapshot, shopAppointments: [...records, booked] });
}

export function recordMachineQualification(memberId: string, input: Pick<Qualification, "operationId" | "previousId" | "machineId" | "level" | "evidence">, actor: { id: string; name: string }) {
  const snapshot = getSnapshot();
  const history = currentSnapshot.machineQualifications ?? [];
  const prior = history.find(row => row.operationId === input.operationId);
  if (prior) {
    if (prior.actorId === actor.id && prior.memberId === memberId && prior.machineId === input.machineId && prior.level === input.level && prior.evidence === input.evidence && prior.previousId === input.previousId) return prior;
    throw Object.assign(new Error("This operation was previously used for a different sign-off."), { statusCode: 409 });
  }
  const member = snapshot.members.find(row => row.id === memberId);
  const machine = snapshot.materials.find(row => row.category === "tool" && row.id === input.machineId);
  if (!member || !machine) throw Object.assign(new Error("Member or machine not found."), { statusCode: 404 });
  if (member.id === actor.id) throw Object.assign(new Error("An independent reviewer must sign this demonstration."), { statusCode: 403 });
  const previous = qualificationFor(snapshot, memberId, machine.id);
  if ((previous?.id ?? null) !== input.previousId || input.level === "revoked" && (!previous || previous.level === "revoked")) {
    throw Object.assign(new Error("Refresh this machine’s qualification history before recording the change."), { statusCode: 409 });
  }
  const record: Qualification = { ...input, id: randomUUID(), memberId, memberName: member.name, machineName: machine.name, actorId: actor.id, actorName: actor.name, recordedAt: new Date().toISOString() };
  replaceCurrentSnapshot({ ...currentSnapshot, machineQualifications: [...history, record] });
  return record;
}

export function recordMachinePairing(taskId: string, input: Pick<Pairing, "operationId" | "previousId" | "machineId" | "operatorId" | "supervisorId" | "operatorSignoff" | "supervisorSignoff">, actor: { id: string; name: string }) {
  const snapshot = getSnapshot();
  const history = currentSnapshot.machinePairings ?? [];
  const prior = history.find(row => row.operationId === input.operationId);
  if (prior) {
    if (prior.actorId === actor.id && prior.taskId === taskId && prior.machineId === input.machineId && prior.operatorId === input.operatorId && prior.supervisorId === input.supervisorId && prior.operatorSignoff === input.operatorSignoff && prior.supervisorSignoff === input.supervisorSignoff && prior.previousId === input.previousId) return prior;
    throw Object.assign(new Error("This operation was previously used for a different pairing."), { statusCode: 409 });
  }
  const previous = history.slice().reverse().find(row => row.taskId === taskId);
  if ((previous?.id ?? null) !== input.previousId) throw Object.assign(new Error("The pairing changed. Refresh before recording a new one."), { statusCode: 409 });
  const eligibility = assessPairing(snapshot, taskId, input);
  if (eligibility.issue || !eligibility.operatorSignoff || !eligibility.operator || !eligibility.machine) throw Object.assign(new Error(eligibility.issue ?? "Operator isn't qualified."), { statusCode: 409 });
  if (eligibility.operatorSignoff.id !== input.operatorSignoff || (eligibility.supervisorSignoff?.id ?? null) !== input.supervisorSignoff) {
    throw Object.assign(new Error("A machine qualification changed. Refresh and review the participants again."), { statusCode: 409 });
  }
  const record: Pairing = { ...input, id: randomUUID(), taskId, machineName: eligibility.machine.name, operatorName: eligibility.operator.name, supervisorName: eligibility.supervisor?.name ?? null,
    operatorSignoff: eligibility.operatorSignoff.id, supervisorSignoff: eligibility.supervisorSignoff?.id ?? null, actorId: actor.id, actorName: actor.name, recordedAt: new Date().toISOString() };
  replaceCurrentSnapshot({ ...currentSnapshot, machinePairings: [...history, record] });
  return record;
}

export function recordBatchMovement(taskId: string, command: Parameters<typeof applyTravelerCommand>[1], actor: string | null) {
  const task = currentSnapshot.tasks.find(item => item.id === taskId);
  if (!task?.manufacturingDetails || task.manufacturingDetails.fulfillmentSource !== "in-house") {
    throw Object.assign(new Error("An in-house manufacturing task is required."), { statusCode: 409 });
  }
  const traveler = applyTravelerCommand(task.batchTraveler, command, actor, task.manufacturingDetails.quantity);
  if (traveler !== task.batchTraveler) {
    replaceCurrentSnapshot({ ...currentSnapshot, tasks: currentSnapshot.tasks.map(item => item.id === taskId ? { ...item, batchTraveler: traveler } : item) });
  }
  return { quantity: traveler.quantity, history: traveler.history, ...travelerBalances(traveler) };
}

export function updateTask(
  taskId: string,
  input: Partial<TaskInput>,
  auditContext: AuditMutationContext = {},
): ReadonlyData<Task> | null {
  const currentTask = currentSnapshot.tasks.find((task) => task.id === taskId);
  if (!currentTask) {
    return null;
  }

  let updatedTask = normalizeTaskTargets({
    ...currentTask,
    ...input,
    completionScopeReviewOrder: currentTask.completionScopeReviewOrder,
    ...normalizeTaskTargetIds(getSnapshot(), input, currentTask),
  });

  if (updatedTask.subsystemIds[0] !== currentTask.subsystemIds[0]) {
    updatedTask = {
      ...updatedTask,
      serialNumber: undefined,
      serial: undefined,
    };
  }

  assertTaskLinks(updatedTask, input.responsibleGroupId === undefined && currentTask.responsibleGroupId !== null);

  if (currentSnapshot.fabricationReleases?.some(entry => entry.taskId === taskId) &&
      (updatedTask.projectId !== currentTask.projectId || updatedTask.manufacturingDetails?.fulfillmentSource !== "outsourced" ||
       JSON.stringify(updatedTask.manufacturingDetails.part) !== JSON.stringify(currentTask.manufacturingDetails?.part) &&
         (updatedTask.manufacturingDetails.part.kind !== "provisional" || currentTask.manufacturingDetails?.part.kind !== "provisional" ||
          updatedTask.manufacturingDetails.part.partNumber !== currentTask.manufacturingDetails.part.partNumber))) {
    throw Object.assign(new Error("Start a new outsourced task for a different released part or project."), { statusCode: 409 });
  }
  if (updatedTask.projectId !== currentTask.projectId || updatedTask.manufacturingDetails?.fulfillmentSource !== currentTask.manufacturingDetails?.fulfillmentSource) {
    assertNoActiveShopAppointments(new Set([taskId]));
  }
  if (currentTask.batchTraveler && (
    updatedTask.projectId !== currentTask.projectId || updatedTask.manufacturingDetails?.fulfillmentSource !== "in-house" ||
    updatedTask.manufacturingDetails.quantity !== currentTask.batchTraveler.quantity ||
    JSON.stringify(updatedTask.manufacturingDetails.part) !== JSON.stringify(currentTask.manufacturingDetails?.part) ||
    updatedTask.manufacturingDetails.processId !== currentTask.manufacturingDetails?.processId
  )) {
    throw Object.assign(new Error("A running batch traveler fixes the project, part, process and batch quantity. Create a new task for a different batch."), { statusCode: 409 });
  }
  const completionScopeChanged = taskCompletionScopeChanged(currentTask, updatedTask);
  if (completionScopeChanged) updatedTask = { ...updatedTask, completionScopeReviewOrder: currentQaReviewOrder() };
  if (updatedTask.status === "complete" && (currentTask.status !== "complete" || completionScopeChanged)) {
    const hasBlockingRisk = currentSnapshot.risks.some((risk) => risk.blocksWork && risk.status !== "resolved" && risk.relatedTargets.some((ref) => ref.kind === "task" && ref.id === taskId));
    if (hasBlockingRisk || getTaskWaitingOnDependencyRecords(updatedTask.id, currentSnapshot).length > 0 || !evaluateTaskCompletion(updatedTask, currentSnapshot).canFinalize) {
      throw Object.assign(new Error("A task cannot be completed until its work log, documentation evidence, mentor-backed QA approval and dependency checks cover its resulting targets."), { statusCode: 409 });
    }
  }
  const nextSnapshot = normalizeSnapshotTaskSerials({
    ...currentSnapshot,
    tasks: currentSnapshot.tasks.map((task) => (task.id === taskId ? updatedTask : task)),
  });
  const savedTask = nextSnapshot.tasks.find((task) => task.id === updatedTask.id) ?? updatedTask;
  publishAuditedSnapshot(nextSnapshot, {
    operation: "update",
    entityType: "task",
    entityId: savedTask.id,
    entityLabel: savedTask.title,
    projectId: savedTask.projectId,
    subsystemId: savedTask.subsystemIds[0] ?? "",
    taskId: savedTask.id,
    memberIds: [savedTask.ownerId, ...savedTask.assigneeIds, savedTask.mentorId],
    actorMemberId: auditContext.actorMemberId === undefined
      ? savedTask.ownerId
      : auditContext.actorMemberId,
    requestId: auditContext.requestId ?? null,
    changedFields: collectChangedFields(
      currentTask,
      savedTask,
    ),
    beforeJson: currentTask,
    afterJson: savedTask,
  });

  return activeSnapshotState().current.tasks.find((record) => record.id === savedTask.id)!;
}

export function removeTask(taskId: string, auditContext: AuditMutationContext = {}) {
  const task = currentSnapshot.tasks.find((candidate) => candidate.id === taskId);
  if (!task) {
    return null;
  }
  assertTasksHaveNoRetainedReferences(new Set([taskId]));
  assertTasksHaveNoCorrectiveLinks(new Set([taskId]));
  const riskIdsToRemove = new Set(currentSnapshot.risks
    .filter((risk) => risk.mitigationTaskId === taskId || (
      (risk.source.kind === "task" || risk.source.kind === "manufacturing-details") && risk.source.id === taskId
    ))
    .map((risk) => risk.id));
  assertRisksHaveNoCorrectiveFindingLinks(riskIdsToRemove);

  replaceCurrentSnapshot({
    ...currentSnapshot,
    tasks: currentSnapshot.tasks.filter((candidate) => candidate.id !== taskId),
    workLogs: currentSnapshot.workLogs.filter((workLog) => workLog.taskId !== taskId),
    qaReports: currentSnapshot.qaReports.filter((report) => !report.targetRefs.some((ref) => ref.kind === "task" && ref.id === taskId)),
    qaRequests: getQaRequests().map((request) => ({ ...request, targetRefs: request.targetRefs.map((ref) => ({ ...ref })) })).filter(
      (request) => !request.targetRefs.some((ref) => ref.kind === "task" && ref.id === taskId),
    ),
    taskDependencies: currentSnapshot.taskDependencies.filter(
      (dependency) => dependency.taskId !== taskId,
    ),
    risks: currentSnapshot.risks.filter((risk) => !riskIdsToRemove.has(risk.id)).map((risk) => ({ ...risk, relatedTargets: risk.relatedTargets.filter((target) => !((target.kind === "task" || target.kind === "manufacturing-details") && target.id === taskId)) })),
  });

  replaceCurrentSnapshot(normalizeSnapshotTaskSerials(currentSnapshot));

  recordAuditAction({
    operation: "delete",
    entityType: "task",
    entityId: task.id,
    entityLabel: task.title,
    projectId: task.projectId,
    subsystemId: task.subsystemIds[0] ?? "",
    taskId: task.id,
    memberIds: [task.ownerId, ...task.assigneeIds, task.mentorId],
    actorMemberId: auditContext.actorMemberId ?? null,
    requestId: auditContext.requestId ?? null,
  });

  return task;
}

function recordProductionItemAudit(
  entityType: "purchase-item",
  operation: "create" | "update" | "delete",
  item: { id: string; title: string; taskId?: string | null; subsystemId?: string; requestedById?: string | null },
  auditContext: AuditMutationContext,
  changedFields?: string[],
) {
  const task = item.taskId ? currentSnapshot.tasks.find((candidate) => candidate.id === item.taskId) : null;
  const subsystem = item.subsystemId ? currentSnapshot.subsystems.find((candidate) => candidate.id === item.subsystemId) : null;
  recordAuditAction({
    operation,
    entityType,
    entityId: item.id,
    entityLabel: item.title,
    projectId: task?.projectId ?? subsystem?.projectId ?? null,
    subsystemId: item.subsystemId ?? task?.subsystemIds[0] ?? "",
    actorMemberId: auditContext.actorMemberId ?? item.requestedById,
    requestId: auditContext.requestId ?? null,
    memberIds: [item.requestedById],
    ...(changedFields === undefined ? {} : { changedFields }),
  });
}

export function createPurchaseItem(
  input: PurchaseItemInput,
  auditContext: AuditMutationContext = {},
) {
  const quantityError = validateDiscretePurchaseQuantity(input);
  if (quantityError) throw Object.assign(new Error(quantityError), { statusCode: 400 });
  const itemIds = new Set(currentSnapshot.purchaseItems.map((item) => item.id));
  const task = currentSnapshot.tasks.find((candidate) => candidate.id === input.taskId);
  const item: PurchaseItem = {
    id: uniqueId(toSlug(input.title) || "purchase-item", itemIds),
    ...input,
    seasonId: task ? currentSnapshot.projects.find((project) => project.id === task.projectId)?.seasonId : undefined,
    projectId: task?.projectId ?? null,
    receipts: [],
  };

  replaceCurrentSnapshot({
    ...currentSnapshot,
    purchaseItems: [...currentSnapshot.purchaseItems, item],
  });

  recordProductionItemAudit("purchase-item", "create", item, auditContext);

  return item;
}

export function updatePurchaseItem(
  itemId: string,
  input: Partial<PurchaseItemInput>,
  auditContext: AuditMutationContext = {},
) {
  const previousItem = currentSnapshot.purchaseItems.find((item) => item.id === itemId);
  if (!previousItem) {
    return null;
  }

  const updatedItem: PurchaseItem = {
    ...previousItem,
    ...input,
    receipts: previousItem.receipts,
  };
  const receiptValidationError = validateReceivedPurchaseItemUpdate(previousItem, updatedItem);
  if (receiptValidationError) {
    throw Object.assign(new Error(receiptValidationError), { statusCode: 409 });
  }
  const quantityError = validateDiscretePurchaseQuantity(updatedItem, previousItem);
  if (quantityError) throw Object.assign(new Error(quantityError), { statusCode: 400 });

  replaceCurrentSnapshot({
    ...currentSnapshot,
    purchaseItems: currentSnapshot.purchaseItems.map((item) =>
      item.id === itemId ? updatedItem : item,
    ),
  });

  recordProductionItemAudit(
    "purchase-item",
    "update",
    updatedItem,
    auditContext,
    collectChangedFields(previousItem, updatedItem),
  );

  return updatedItem;
}

export function receivePurchaseItem(
  itemId: string,
  input: { operationId: string; quantity: number; location: string },
  auditContext: AuditMutationContext = {},
) {
  const item = currentSnapshot.purchaseItems.find((candidate) => candidate.id === itemId);
  if (!item) return { error: "not-found" as const };
  const receipts = item.receipts ?? [];
  const validInputQuantity = Number.isFinite(input.quantity) && input.quantity > 0 && input.quantity <= MAX_RECEIPT_QUANTITY;
  const quantity = validInputQuantity ? Number(input.quantity.toFixed(12)) : Number.NaN;
  const normalizedQuantityIsValid = validInputQuantity && quantity > 0;
  const location = input.location.trim();
  const priorOperation = receipts.find((receipt) => receipt.operationId === input.operationId);
  if (priorOperation) {
    if (!normalizedQuantityIsValid || priorOperation.quantity !== quantity || priorOperation.location !== location) return { error: "operation-conflict" as const };
    return { item, receipt: priorOperation, replayed: true as const };
  }
  if (!normalizedQuantityIsValid) return { error: "invalid-quantity" as const };
  if (item.quantity === null) return { error: "unknown-purchase-quantity" as const };
  const createsPartInstances = item.kind !== "manufacturing-service" && item.partDefinitionId !== null;
  if (createsPartInstances && !currentSnapshot.partDefinitions.some((definition) => definition.id === item.partDefinitionId)) {
    return { error: "missing-part-definition" as const };
  }
  if (createsPartInstances && !Number.isSafeInteger(input.quantity)) return { error: "invalid-quantity" as const };
  if (item.orderStatus !== "ordered" && item.orderStatus !== "shipped" && item.orderStatus !== "delivered") return { error: "not-ordered" as const };
  const received = Number(receipts.reduce((total, receipt) => total + receipt.quantity, 0).toFixed(12));
  const floatingPointTolerance = Number.EPSILON * Math.max(1, Math.abs(item.quantity), Math.abs(received), Math.abs(quantity)) * 8;
  if (received + quantity - item.quantity > floatingPointTolerance) {
    return { error: "over-receipt" as const };
  }
  const task = item.taskId ? currentSnapshot.tasks.find((candidate) => candidate.id === item.taskId) : undefined;
  const projectId = task?.projectId ?? item.projectId ?? currentSnapshot.projects.find((project) => project.seasonId === item.seasonId && project.projectType === "operations")?.id;
  if ((!task && item.taskId) || !projectId) return { error: "not-found" as const };

  const receiptIds = new Set(receipts.map((receipt) => receipt.id));
  const receiptId = uniqueId(`${item.id}-receipt`, receiptIds);
  // Part identity wins for COTS items created from a part definition, which
  // may also carry that definition's source material ID.
  const isMaterialPurchase = item.kind !== "manufacturing-service" && item.partDefinitionId === null && item.materialId !== null;
  const material = isMaterialPurchase && item.materialId
    ? currentSnapshot.materials.find((candidate) => candidate.id === item.materialId)
    : undefined;
  if (isMaterialPurchase && !material) return { error: "not-found" as const };
  const recordedAt = new Date().toISOString();
  const stock = material ? planPurchasedStock(material, currentSnapshot.materialTransactions, {
    operationId: input.operationId, quantity, location, purchaseItemId: item.id,
    purchaseReceiptId: receiptId, taskId: item.taskId, projectId, recordedAt,
    actorMemberId: auditContext.actorMemberId ?? null,
  }) : null;
  if (stock && "error" in stock) return stock;
  const partIds = new Set(currentSnapshot.partInstances.map((part) => part.id));
  const partInstances = createsPartInstances
    ? Array.from({ length: input.quantity }, () => {
      const id = uniqueId(`part-instance-${item.partDefinitionId}`, partIds);
      partIds.add(id);
      const part: PartInstance = {
        id,
        ...normalizePmCadProvenance({}),
        partDefinitionId: item.partDefinitionId!,
        intendedSubsystemId: task?.subsystemIds[0] ?? null,
        intendedMechanismId: null,
        location: { kind: "stock", location: input.location },
        photoUrl: "",
      };
      return part;
    })
    : [];
  const receipt: PurchaseReceipt = {
    id: receiptId,
    operationId: input.operationId,
    quantity,
    location,
    receivedAt: recordedAt,
    partInstanceIds: partInstances.map((part) => part.id),
  };
  const updatedItem: PurchaseItem = { ...item, receipts: [...receipts, receipt] };
  const nextSnapshot = {
    ...currentSnapshot,
    purchaseItems: currentSnapshot.purchaseItems.map((candidate) => candidate.id === itemId ? updatedItem : candidate),
    materials: stock ? currentSnapshot.materials.map(row => row.id === stock.material.id ? stock.material : row) : currentSnapshot.materials,
    materialTransactions: stock ? [...currentSnapshot.materialTransactions, stock.transaction] : currentSnapshot.materialTransactions,
    partInstances: [...currentSnapshot.partInstances, ...partInstances],
  };
  replaceCurrentSnapshot(nextSnapshot);
  recordProductionItemAudit("purchase-item", "update", updatedItem, auditContext, ["receipts"]);
  return { item: updatedItem, receipt, replayed: false as const };
}

export function removePurchaseItem(
  itemId: string,
  auditContext: AuditMutationContext = {},
) {
  const item = currentSnapshot.purchaseItems.find(
    (candidate) => candidate.id === itemId,
  );
  if (!item) {
    return null;
  }

  if ((item.receipts ?? []).length > 0) return { error: "has-receipts" as const };

  replaceCurrentSnapshot({
    ...currentSnapshot,
    purchaseItems: currentSnapshot.purchaseItems.filter(
      (candidate) => candidate.id !== itemId,
    ),
  });

  recordProductionItemAudit("purchase-item", "delete", item, auditContext);

  return item;
}

export function createMember(input: MemberInput) {
  const memberIds = new Set(currentSnapshot.members.map((member) => member.id));
  for (const record of currentSnapshot.machineQualifications ?? []) {
    memberIds.add(record.memberId);
    memberIds.add(record.actorId);
  }
  for (const pairing of currentSnapshot.machinePairings ?? []) memberIds.add(pairing.actorId);
  for (const slot of currentSnapshot.shopAppointments ?? []) {
    memberIds.add(slot.actorId);
    if (slot.withdrawal) memberIds.add(slot.withdrawal.actorId);
  }
  for (const hold of currentSnapshot.eventSpares ?? []) for (const entry of hold.history) memberIds.add(entry.actorId);
  const fallbackSeasonId = currentSnapshot.seasons[0]?.id ?? "default-season";
  const seasonId = input.seasonId ?? fallbackSeasonId;
  const activeSeasonIds = uniqueIds([...(input.activeSeasonIds ?? []), seasonId]);
  const member: Member = {
    id: uniqueId(toSlug(input.name) || "member", memberIds),
    name: input.name,
    email: (input.email ?? "").trim(),
    photoUrl: (input.photoUrl ?? "").trim(),
    role: input.role,
    elevated: isElevatedMemberRole(input.role),
    seasonId,
    activeSeasonIds: activeSeasonIds.length > 0 ? activeSeasonIds : [seasonId],
    plannedWeeklyAttendanceHours: normalizePlannedWeeklyAttendanceHours(
      input.plannedWeeklyAttendanceHours,
    ),
    plannedAttendanceDays: normalizePlannedAttendanceDays(input.plannedAttendanceDays),
    plannedAttendanceNotes: (input.plannedAttendanceNotes ?? "").trim(),
  };

  replaceCurrentSnapshot({
    ...currentSnapshot,
    members: [...currentSnapshot.members, member],
  });

  recordAuditAction({
    operation: "create",
    entityType: "member",
    entityId: member.id,
    entityLabel: member.name,
    actorMemberId: member.id,
    memberIds: [member.id],
    detailsJson: getSeasonAuditDetails(member),
  });

  return member;
}

function assertMemberTaskPeople(memberId: string, candidate: SnapshotView, operation: "changing this person's role" | "removing this person") {
  const tasksById = new Map(candidate.tasks.map((task) => [task.id, task]));
  const invalid = currentSnapshot.tasks.filter((task) => {
    if (task.ownerId !== memberId && task.mentorId !== memberId && !task.assigneeIds.includes(memberId)) return false;
    const retained = tasksById.get(task.id)!;
    return (!retained.ownerId && !retained.mentorId && retained.assigneeIds.length === 0) ||
      validateTaskPeople(candidate, retained);
  });
  if (invalid.length) throw Object.assign(new Error(`Reassign ${invalid.length} task${invalid.length === 1 ? "" : "s"} before ${operation}.`), { statusCode: 409 });
}

export function updateMember(
  memberId: string,
  input: Partial<MemberInput>,
  auditContext: AuditMutationContext = {},
) {
  const previousMember = currentSnapshot.members.find((member) => member.id === memberId);
  if (!previousMember) {
    return null;
  }

  const nextRole = input.role ?? previousMember.role;
  const nextEmail = input.email === undefined ? previousMember.email : input.email.trim();
  const nextPhotoUrl =
    input.photoUrl === undefined ? previousMember.photoUrl : input.photoUrl.trim();
  const nextSeasonId = input.seasonId ?? previousMember.seasonId;
  const nextActiveSeasonIds = uniqueIds([
    ...(input.activeSeasonIds ?? previousMember.activeSeasonIds ?? [previousMember.seasonId]),
    nextSeasonId,
  ]);
  const nextPlannedWeeklyAttendanceHours =
    input.plannedWeeklyAttendanceHours === undefined
      ? normalizePlannedWeeklyAttendanceHours(previousMember.plannedWeeklyAttendanceHours)
      : normalizePlannedWeeklyAttendanceHours(input.plannedWeeklyAttendanceHours);
  const nextPlannedAttendanceDays =
    input.plannedAttendanceDays === undefined
      ? normalizePlannedAttendanceDays(previousMember.plannedAttendanceDays)
      : normalizePlannedAttendanceDays(input.plannedAttendanceDays);
  const nextPlannedAttendanceNotes =
    input.plannedAttendanceNotes === undefined
      ? previousMember.plannedAttendanceNotes ?? ""
      : input.plannedAttendanceNotes.trim();
  const updatedMember: Member = {
    ...previousMember,
    ...input,
    role: nextRole,
    email: nextEmail,
    photoUrl: nextPhotoUrl,
    seasonId: nextSeasonId,
    activeSeasonIds:
      nextActiveSeasonIds.length > 0 ? nextActiveSeasonIds : [nextSeasonId],
    elevated: isElevatedMemberRole(nextRole),
    plannedWeeklyAttendanceHours: nextPlannedWeeklyAttendanceHours,
    plannedAttendanceDays: nextPlannedAttendanceDays,
    plannedAttendanceNotes: nextPlannedAttendanceNotes,
  };

  const candidate = {
    ...currentSnapshot,
    members: currentSnapshot.members.map((member) => member.id === memberId ? updatedMember : member),
  };
  if (nextRole !== previousMember.role) assertMemberTaskPeople(memberId, candidate, "changing this person's role");
  publishAuditedSnapshot(candidate, {
    operation: "update",
    entityType: "member",
    entityId: updatedMember.id,
    entityLabel: updatedMember.name,
    actorMemberId: auditContext.actorMemberId ?? updatedMember.id,
    requestId: auditContext.requestId ?? null,
    memberIds: [updatedMember.id],
    detailsJson: getSeasonAuditDetails(previousMember, updatedMember),
    changedFields: collectChangedFields(
      previousMember,
      updatedMember,
    ),
  });

  return updatedMember;
}

export function removeMember(memberId: string, auditContext: AuditMutationContext = {}) {
  const member = currentSnapshot.members.find((candidate) => candidate.id === memberId);
  if (!member) {
    return null;
  }

  if (currentSnapshot.stockCuts?.some(row => row.actorId === memberId) ||
      currentSnapshot.physicalCounts?.some(row => row.counterId === memberId || row.approval?.reviewerId === memberId) ||
      currentSnapshot.materialTransactions.some((entry) => entry.actorMemberId === memberId)) {
    throw Object.assign(new Error("Members referenced by material history cannot be deleted."), { statusCode: 409 });
  }
  const cancelledQaTaskIds = new Set(getQaRequests()
    .filter((request) => request.mentorId === memberId && (request.status === "requested" || request.status === "in-review"))
    .flatMap((request) => request.targetRefs.filter((ref) => ref.kind === "task").map((ref) => ref.id)));
  const candidate = {
    ...currentSnapshot,
    members: currentSnapshot.members.filter((candidate) => candidate.id !== memberId),
    responsibleGroups: currentSnapshot.responsibleGroups.map((group) => ({
      ...group,
      memberIds: group.memberIds.filter((id) => id !== memberId),
      primaryMemberIds: group.primaryMemberIds.filter((id) => id !== memberId),
    })),
    subsystems: currentSnapshot.subsystems.map((subsystem) => ({
      ...subsystem,
      responsibleEngineerId:
        subsystem.responsibleEngineerId === memberId
          ? null
          : subsystem.responsibleEngineerId,
      mentorIds: subsystem.mentorIds.filter((mentorId) => mentorId !== memberId),
    })),
    tasks: currentSnapshot.tasks.map((task) => ({
      ...task,
      ownerId: task.ownerId === memberId ? null : task.ownerId,
      assigneeIds: (task.assigneeIds ?? []).filter(
        (assigneeId) => assigneeId !== memberId,
      ),
      mentorId: task.mentorId === memberId ? null : task.mentorId,
      status: cancelledQaTaskIds.has(task.id) && task.status === "waiting-for-qa" ? "in-progress" as const : task.status,
    })),
    risks: currentSnapshot.risks.map((risk) => ({
      ...risk,
      ownerMemberId: risk.ownerMemberId === memberId ? null : risk.ownerMemberId,
      createdByMemberId: risk.createdByMemberId === memberId ? null : risk.createdByMemberId,
    })),
    workLogs: currentSnapshot.workLogs.map((workLog) => ({
      ...workLog,
      createdById: workLog.createdById === memberId ? null : workLog.createdById,
      participantIds: workLog.participantIds.filter(
        (participantId) => participantId !== memberId,
      ),
    })),
    attendanceRecords: currentSnapshot.attendanceRecords.filter(
      (record) => record.memberId !== memberId,
    ),
    purchaseItems: currentSnapshot.purchaseItems.map((item) => ({
      ...item,
      approvedById: item.approvedById === memberId ? null : item.approvedById,
    })),
    qaReports: currentSnapshot.qaReports.map((report) => ({
      ...report,
      createdByMemberId: report.createdByMemberId === memberId ? null : report.createdByMemberId,
      participantIds: report.participantIds.filter((participantId) => participantId !== memberId),
      mentorId: report.mentorId === memberId ? null : report.mentorId,
      requestedById: report.requestedById === memberId ? null : report.requestedById,
      ...(report.reportType === "qa" ? { reviewedById: report.reviewedById === memberId ? null : report.reviewedById } : {}),
    })),
    teamReports: currentSnapshot.teamReports.map((report) => ({
      ...report,
      createdByMemberId: report.createdByMemberId === memberId ? null : report.createdByMemberId,
      participantIds: report.participantIds.filter((participantId) => participantId !== memberId),
      mentorId: report.mentorId === memberId ? null : report.mentorId,
      requestedById: report.requestedById === memberId ? null : report.requestedById,
    })),
    qaRequests: getQaRequests()
      .filter((request) => request.mentorId !== memberId)
      .map((request) => ({
        ...request,
        targetRefs: request.targetRefs.map((ref) => ({ ...ref })),
        requestedById: request.requestedById === memberId ? null : request.requestedById,
      })),
  };
  assertMemberTaskPeople(memberId, candidate, "removing this person");
  publishAuditedSnapshot(candidate, {
    operation: "delete",
    entityType: "member",
    entityId: member.id,
    entityLabel: member.name,
    actorMemberId: auditContext.actorMemberId ?? member.id,
    requestId: auditContext.requestId ?? null,
    memberIds: [member.id],
    detailsJson: { ...getSeasonAuditDetails(member), cancelledQaTaskIds: [...cancelledQaTaskIds] },
  });

  return member;
}

export function findSubsystem(subsystemId: string): SnapshotView["subsystems"][number] | undefined {
  return currentSnapshot.subsystems.find((subsystem) => subsystem.id === subsystemId);
}

export function findMilestone(milestoneId: string): SnapshotView["milestones"][number] | undefined {
  return currentSnapshot.milestones.find((milestone) => milestone.id === milestoneId);
}

export function findMechanism(mechanismId: string): SnapshotView["mechanisms"][number] | undefined {
  return currentSnapshot.mechanisms.find((mechanism) => mechanism.id === mechanismId);
}

export function findProject(projectId: string): SnapshotView["projects"][number] | undefined {
  return currentSnapshot.projects.find((project) => project.id === projectId);
}

export function findWorkstream(workstreamId: string): SnapshotView["workstreams"][number] | undefined {
  return currentSnapshot.workstreams.find((workstream) => workstream.id === workstreamId);
}

export function findPartDefinition(partDefinitionId: string): SnapshotView["partDefinitions"][number] | undefined {
  return currentSnapshot.partDefinitions.find((partDefinition) => partDefinition.id === partDefinitionId);
}

export function findPartInstance(partInstanceId: string): SnapshotView["partInstances"][number] | undefined {
  return currentSnapshot.partInstances.find((partInstance) => partInstance.id === partInstanceId);
}

export function findMaterial(materialId: string): SnapshotView["materials"][number] | undefined {
  return currentSnapshot.materials.find((material) => material.id === materialId);
}

export function findArtifact(artifactId: string): SnapshotView["artifacts"][number] | undefined {
  return currentSnapshot.artifacts.find((artifact) => artifact.id === artifactId);
}

export function findRisk(riskId: string): SnapshotView["risks"][number] | undefined {
  return currentSnapshot.risks.find((risk) => risk.id === riskId);
}
