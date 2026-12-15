import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { readGrantDesk, updateGrant } from "../../src/data/store";
import { grantRecord, type GrantApplication } from "../../src/domain/grantApplications";

const id = () => "local-" + randomUUID().replaceAll("-", "");
const project = "project-outreach-2026";
export function exerciseGrantApplications(packetId: string) {
  const desk = readGrantDesk(project);
  const [lead, mentor] = desk.members;
  const obligation = { id: id(), title: "Event outcomes", due: "2021-06-30", leadId: lead.id };
  const grants = [id(), id()];
  for (const [index, grant] of grants.entries()) {
    const record = (revision: number, command: GrantApplication["entries"][number]["command"], actor = lead.id, canDecide = false) =>
      updateGrant(project, { revision, command, id: grant, operationId: id() }, actor, canDecide);
    record(0, { kind: "open", title: "Student outreach", funder: "Funder " + index, deadline: "2021-01-20", leadId: lead.id, requestedCents: 50000 });
    record(1, { kind: "screen", eligible: true, criteria: "Community teams with school partnership" });
    const submission = { kind: "submit" as const, packetId, submitted: "2021-01-01", reference: "Receipt " + index };
    assert.throws(() => record(2, submission, mentor.id), /lead/);
    record(2, submission);
    if (index === 0) {
      const award = { kind: "decision" as const, outcome: "awarded" as const, awardedCents: 25000, reference: "Award letter", reports: [obligation] };
      assert.throws(() => record(3, award), /mentor/);
      record(3, award, mentor.id, true);
      const report = { kind: "report" as const, reportId: obligation.id, submitted: "2021-05-01", reference: "Report receipt" };
      assert.throws(() => record(4, { ...report, submitted: "2099-01-01" }), /actual report date/);
      assert.throws(() => record(4, { ...report, submitted: "2020-12-31" }), /actual report date/);
      const operation = { id: grant, operationId: id(), revision: 4, command: report };
      updateGrant(project, operation, lead.id, false);
      const persisted = updateGrant(project, operation, lead.id, false).grants.find(row => row.id === grant)!;
      assert.ok(grantRecord.safeParse({ ...persisted, entries: persisted.entries.map(row => ({ ...row, actorName: "A".repeat(161) })) }).success);
      assert.throws(() => record(5, report), /outstanding/);
    } else {
      record(3, { kind: "decision", outcome: "declined", awardedCents: 0, reference: "Funding round closed", reports: [] }, mentor.id, true);
      assert.throws(() => record(4, { kind: "report", reportId: obligation.id, submitted: "2021-04-01", reference: "Other grant" }), /outstanding/);
    }
  }
}
