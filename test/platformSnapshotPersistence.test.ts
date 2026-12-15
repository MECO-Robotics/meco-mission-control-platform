import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { spawnSync } from "node:child_process";
import { test } from "node:test";
import { checkOutreachSnapshotOwnership } from "./helpers/outreachEvidence";

function runProductionStoreScript(snapshotPath: string, source: string, nodeEnv = "production", expectedStatus = 0) {
  const isolatedSource = `
    const __testStoreImport = await import("./src/data/store.ts");
    const __testStoreModule = __testStoreImport.default ?? __testStoreImport;
    const __testStoreOwner = __testStoreModule.createPlatformStore({ durability: "durable", snapshotPath: process.env.PLATFORM_SNAPSHOT_PATH });
    await __testStoreOwner.run(async () => {
      ${source}
    });
  `;
  const result = spawnSync(
    process.execPath,
    ["--import", "tsx", "--input-type=module", "--eval", isolatedSource],
    {
      cwd: process.cwd(),
      encoding: "utf8",
      env: {
        ...process.env,
        NODE_ENV: nodeEnv,
        DATABASE_URL: "postgresql://postgres:postgres@localhost:5432/meco_platform?schema=public",
        CORS_ORIGIN: "https://mission-control.example.test",
        AUTH_EMAIL_SMTP_HOST: "smtp.example.test",
        AUTH_EMAIL_FROM: "noreply@example.test",
        PLATFORM_SNAPSHOT_PATH: snapshotPath,
      },
    },
  );
  assert.equal(result.status, expectedStatus, result.stderr || result.stdout);
  return result.stdout.trim();
}

test("default development platform stores acknowledge only durable commits and survive forced process exit", () => {
  checkOutreachSnapshotOwnership();
  const directory = mkdtempSync(join(tmpdir(), "meco-development-durable-"));
  const snapshotPath = join(directory, "platform-snapshot.json");
  try {
    runProductionStoreScript(snapshotPath, `
      const imported = await import("./src/data/store.ts"); const store = imported.default ?? imported;
      const owner = store.createPlatformStore();
      process.env.NODE_ENV = "test";
      await owner.run(async () => {
        const tx = await store.acquireSnapshotMutation(); tx.enter();
        const retro = await import("./test/helpers/retrospectiveHandoff.ts"); (retro.default ?? retro).exerciseRetrospectiveHandoff();
        const pitEvent = "week-zero-may-09";
        const runnerProfile = { name: "Pit runner", email: "first-runner@example.test", role: "student" };
        const pitActor = store.createMember(runnerProfile);
        const otherRunner = { id: "crew-helper", name: "Helper" };
        const pitRequest = "pit-help-req";
        const sign = (cmd, actor=pitActor) => store.recordPitAssistance(pitEvent, cmd, actor, false);
        sign({ kind:"request",operationId:pitRequest, team:1100, need:"One belt",meetingPoint:"Pit 1100",neededBy:"Q15" });
        const offer = (id, previousId, team) => ({kind:"offer",operationId:id,requestId:pitRequest,previousId,team,supply:"A belt",pickup:"At the cart"});
        sign(offer("pit-offer-one",pitRequest,179),otherRunner);
        sign(offer("pit-offer-two","pit-offer-one",971),otherRunner);
        const accept = {kind:"accept",operationId:"pit-accept-one",requestId:pitRequest,previousId:"pit-offer-two",replacesOfferId:null,offerId:"pit-offer-one",note:"Confirmed"};
        const { throws: rejectPit } = await import("node:assert/strict");
        rejectPit(() => sign(accept,otherRunner),/request owner/);
        sign(accept); sign(accept);
        rejectPit(() => sign({...accept,operationId:"pit-stale-two",offerId:"pit-offer-two"}),/changed/);
        rejectPit(() => store.updateMilestone(pitEvent,{type:"practice"}),/robot competition/);
        sign({kind:"withdraw",operationId:"pit-withdrawn-one",requestId:pitRequest,previousId:"pit-accept-one",offerId:"pit-offer-one",note:"Volunteer unavailable"},otherRunner);
        sign({...accept,operationId:"pit-accept-two",previousId:"pit-withdrawn-one",offerId:"pit-offer-two"});
        sign({kind:"fulfill",operationId:"pit-handed-off",requestId:pitRequest,previousId:"pit-accept-two",note:"Received at cart 971"});
        store.removeMember(pitActor.id);
        const successor = store.createMember({ ...runnerProfile, email: "next-runner@example.test" });
        const { equal, notEqual } = await import("node:assert/strict");
        const signed = store.getSnapshot().pitAssistance.find(row => row.id === pitRequest).history[0];
        equal(signed.actorId, pitActor.id);
        notEqual(successor.id, signed.actorId);
        const task = store.getSnapshot().tasks[0];
        store.updateTask(task.id, { title: "Development durable command" });
        const db = store.getSnapshot();
        const outreach = store.readOutreachRegister("project-outreach-2026");
        const activity = outreach.events[0].id;
        const eventDraft = { ...db.milestones.find(item => item.id === activity), title: "Recreated showcase" };
        const deletedId = store.createMilestone(eventDraft).id;
        store.removeMilestone(deletedId);
        if (store.createMilestone(eventDraft).id === deletedId) throw new Error("A recreated event reused its deleted evidence identity");
        store.saveOutreachEvidence("project-outreach-2026", activity, { revision: 0, date: "2026-11-30", sourceId: outreach.sources[0].id, visits: 40, volunteers: 6 });
        store.saveAwardPacket("project-outreach-2026", { id: "local-" + "3".repeat(32), title: "Fall report", from: "2026-11-01", through: "2026-11-30", revisions: { [activity]: 1 } });
        const sponsors = (await import("./test/helpers/sponsorAgreements.ts")).default;
        sponsors.exerciseSponsorRenewal();
        const grantChecks = (await import("./test/helpers/grantApplications.ts")).default;
        grantChecks.exerciseGrantApplications("local-" + "3".repeat(32));
        const event = db.milestones.find(row => row.type === "competition" && row.projectIds.includes("project-robot-2026"));
        const dom = (await import("./src/domain/matchTurnaround.ts")).default;
        const [student, repairer] = dom.turnaroundCrew(db, event.id);
        const inspectionsOnly = store.createMilestone({ ...event, title: "Turnaround-only competition" });
        store.recordTurnaround(inspectionsOnly.id, { kind: "start", operationId: "isolated-round", match: "Q1", checks: ["Battery retention"] }, student.id);
        rejectPit(() => store.removeMilestone(inspectionsOnly.id), { statusCode: 409, message: /signed match turnaround/ });
        const evidence = { session: "Qualification 3", reference: "Driver Station 14h05 log", timeReference: "00:16.3" };
        store.recordRobotFault("drive", {kind:"observe", operationId:"observed-fault", symptom:"Drive output dropped", componentId:null, evidence}, student);
        store.recordRobotFault("drive", {kind:"intervene", operationId:"replaced-lead", caseId:"observed-fault", previousEntryId:"observed-fault", work:"Replaced connector", changedComponent:"Spare lead C"}, repairer);
        store.recordRobotFault("drive", {kind:"check", operationId:"followup-test", caseId:"observed-fault", previousEntryId:"replaced-lead", outcome:"not-reproduced", observation:"Normal response under load", evidence:{...evidence,session:"Bench", reference:"Test video",timeReference:"00:12"}}, student);
        store.recordRobotFault("drive", {kind:"close", operationId:"case-closure", caseId:"observed-fault", previousEntryId:"followup-test", decision:"Resume field trials"}, repairer);
        for (const match of ["Q1", "Q2"]) store.recordTurnaround(event.id, {kind:"start", operationId:match, match, checks:["Battery retention"]}, student.id);
        store.recordTurnaround(event.id, {kind:"fail", operationId:"fail", matchId:"Q1", check:0, previousId:null, assigneeId:repairer.id, note:"Strap loose"}, student.id);
        const sheet = store.getRobotConfigurations("climber");
        const part = sheet.installed[0];
        const result = store.createTestResult({ projectId: sheet.projectId, targetRefs: [{ kind: "part-instance", id: part.instanceId }], title: "Encoder bench", status: "pass" });
        const benchEvidence = store.getRobotConfigurations("climber").results.find(test => test.id === result.id);
        const request = { operationId:"practice-configuration", robot:"practice", label:"Practice baseline", sourceId:null, basis:sheet.basis,
          additions:[], changes:[], evidence:[{id:benchEvidence.id, basis:benchEvidence.basis}] };
        const practice = store.saveRobotConfiguration("climber", request, student);
        store.saveRobotConfiguration("climber", request, student);
        const { throws: rejectsCapture } = await import("node:assert/strict");
        rejectsCapture(() => store.saveRobotConfiguration("climber", { ...request, operationId:"stale-test", evidence:[{id:benchEvidence.id,basis:"old"}] }, student), /selected test changed/);
        rejectsCapture(() => store.saveRobotConfiguration("climber", { ...request, operationId:"absent-test", changes:[{instanceId:part.instanceId, installed:false, revision:"B"}] }, student), /fitted component|no longer covers/);
        rejectsCapture(() => store.saveRobotConfiguration("climber", {...request, operationId:"wrong-revision", changes:[{instanceId:part.instanceId, installed:true, revision:"changed-revision"}]},student), /no longer covers/);
        store.saveRobotConfiguration("climber", {...request, operationId:"competition-configuration", robot:"competition", label:"Competition A",
          sourceId:practice.id, changes:[{instanceId:part.instanceId, installed:true, revision:"changed-revision"}], evidence:[] }, student);
        const robot = db.projects.find(row => row.id === "project-robot-2026");
        const charge = {kind:"charged", packId:"pack-A", previousId:"pack-A", operationId:"charge-A"};
        store.recordBattery(robot, {kind:"register", label:"A-12", operationId:"pack-A"}, student, false);
        store.recordBattery(robot, charge, student, false);
        const use = {kind:"checkout", packId:"pack-A", previousId:"charge-A", operationId:"use-A", robot:"Competition"};
        store.recordBattery(robot, use, student, false);
        store.recordBattery(robot, use, student, false);
        const {throws} = await import("node:assert/strict");
        throws(() => store.recordBattery(robot, {...use, robot:"Practice", operationId:"race"}, repairer, false), /changed/);
        store.recordBattery(robot, {kind:"return", packId:"pack-A", previousId:"use-A", operationId:"return-A"}, student, false);
        store.recordBattery(robot, {kind:"hold", packId:"pack-A", previousId:"return-A", operationId:"hold-A", note:"Case damage reported"}, student, false);
        store.recordBattery(robot, {...charge, previousId:"hold-A", operationId:"recharge-A"}, student, false);
        const assignment = {operationId:"coverage-red1", previousId:null, first:1, last:3, station:"Red 1", fromScout:null, toScout:student.id};
        store.saveScoutCoverage(event.id, assignment, repairer);
        const token = "3".repeat(64);
        store.prepareScoutingSheet(event.id, token, student);
        const scouting = {version:1, eventId:event.id, token, observations:[
          {id:"scout-first", match:"Q1", station:"Red 1", team:42, status:"observed", cycles:0, note:"Played defense"}
        ]};
        store.uploadScoutEntries(event.id, scouting, repairer);
        await tx.commit(); tx.release();
        if (store.getSnapshot().tasks[0].title !== "Development durable command") throw new Error("Committed state was not published");
        process.exit(0);
      });
    `, "development");
    const persisted = JSON.parse(readFileSync(snapshotPath, "utf8"));
    assert.equal(persisted.tasks[0].title, "Development durable command");
    assert.deepEqual(persisted.retrospectiveActions[0].history.map((entry: {command: {kind: string}}) => entry.command.kind), ["open","implement","reschedule","implement","verify"]);
    const handoff = persisted.pitAssistance[0];
    assert.deepEqual(handoff.history.map((row: { command: { kind: string } }) => row.command.kind), ["request","offer","offer","accept","withdraw","accept","fulfill"]);
    runProductionStoreScript(snapshotPath, `
      const imported = await import("./src/data/store.ts"); const store = imported.default ?? imported;
      const sponsors = (await import("./test/helpers/sponsorAgreements.ts")).default;
      sponsors.confirmSponsorRenewal();
      const outreach = store.readOutreachRegister("project-outreach-2026");
      const grantDesk = store.readGrantDesk("project-outreach-2026");
      if (grantDesk.grants.length !== 2 || !grantDesk.grants.some(g => g.entries.at(-1).command.kind === "report" && g.entries.at(-1).actorName)) throw new Error("Grant decisions, report or signer was lost after restart");
      if (outreach.packets[0]?.evidence[0]?.visits !== 40 || outreach.evidence[0]?.volunteers !== 6) throw new Error("Award packet or live count was lost at restart");
      const event = store.getSnapshot().milestones.find(row => row.type === "competition" && row.projectIds.includes("project-robot-2026"));
      const dom = (await import("./src/domain/matchTurnaround.ts")).default;
      const [student, repairer] = dom.turnaroundCrew(store.getSnapshot(), event.id);
      const tx = await store.acquireSnapshotMutation(); tx.enter();
      try {
        const robot = store.getSnapshot().projects.find(row => row.id === "project-robot-2026");
        const {throws: assertThrows, equal} = await import("node:assert/strict");
        const fitted = store.getRobotConfigurations("climber").history;
        const { deepEqual } = await import("node:assert/strict");
        deepEqual(fitted.map(row => [row.request.robot, row.parts[0].revision, row.results[0]?.title ?? null]), [["practice",store.getRobotConfigurations("climber").installed[0].revision,"Encoder bench"],["competition","changed-revision",null]]);
        const record = store.robotFaultSheet("drive").cases[0];
        equal(record.state, "closed");
        const recurrence = {kind:"check", operationId:"next-recurrence", caseId:record.id, previousEntryId:"case-closure", outcome:"symptom-returned", observation:"Output dropped again", evidence:{session:"Qualification 7",reference:"DS log 17h21",timeReference:"00:49"}};
        assertThrows(() => store.recordRobotFault("drive", {...recurrence,previousEntryId:"followup-test"}, student), /changed/);
        store.recordRobotFault("drive", recurrence, student);
        store.recordRobotFault("drive", recurrence, student);
        equal(store.robotFaultSheet("drive").cases[0].state,"recurred");
        equal(store.robotFaultSheet("drive").cases[0].entries.length,5);
        const pack = store.getSnapshot().batteryPacks[0];
        equal(pack.history.length, 6);
        assertThrows(() => store.recordBattery(robot, {kind:"checkout", packId:pack.id, previousId:"recharge-A", operationId:"held-use", robot:"Practice"}, repairer, false), /available/);
        const clearance = {kind:"clear", packId:pack.id, previousId:"recharge-A", operationId:"clear-A", note:"Mentor reviewed reported damage"};
        assertThrows(() => store.recordBattery(robot, clearance, student, false), /mentor/);
        store.recordBattery(robot, clearance, repairer, true);
        store.recordBattery(robot, {kind:"checkout", packId:pack.id, previousId:"clear-A", operationId:"practice-use", robot:"Practice"}, student, false);
        const {equal: assertEqual, throws: assertScoutThrows} = await import("node:assert/strict");
        const scoutSheet = store.getSnapshot().scoutingSheets[0];
        assertEqual(scoutSheet.scoutId, student.id);
        assertEqual(scoutSheet.entries[0].uploaderId, repairer.id);
        const pit = (command, actor = repairer, manager = true) => store.recordPitInterview(event.id, command, actor, manager);
        const visit = {kind:"schedule", team:42, assigneeId:student.id, meetup:"Pit entrance after Q1", question:"What cycle rate can you maintain?", operationId:"visit-42"};
        pit(visit);
        const report = {kind:"report", visitId:"visit-42", previousId:"visit-42", operationId:"answer-1", claim:"Three cycles"};
        assertScoutThrows(() => pit(report), /assigned scout/);
        pit(report, student, false);
        pit(report, student, false);
        const {interviewSources} = (await import("./src/domain/pitInterview.ts")).default;
        const source = interviewSources([scoutSheet], event.id)[0];
        const followup = {kind:"followup", visitId:"visit-42", previousId:"answer-1", operationId:"compare-1", assigneeId:repairer.id, meetup:"After Q2", question:"Did defense change your plan?", sourceId:source.id, comparison:"conflicts", rationale:"No cycles observed in Q1"};
        assertScoutThrows(() => pit({...followup, sourceId:"another-source"}), /this team/);
        pit(followup);
        pit({...report, previousId:"compare-1", operationId:"answer-2", claim:"We played defense for our partner"}, repairer, false);
        const close = {kind:"finish", visitId:"visit-42", previousId:"answer-2", operationId:"close-visit", reason:"Defense assignment explains the Q1 difference"};
        assertScoutThrows(() => pit(close, student, false), /lead/);
        pit(close);
        const journal = store.getSnapshot().pitInterviews[0].history;
        assertEqual(journal.length, 5);
        assertEqual(journal[2].source.cycles, 0);
        assertEqual(journal[1].actorId, student.id);
        const rotate = {operationId:"cover-relief", previousId:"coverage-red1", first:1, last:3, station:"Red 1", fromScout:student.id, toScout:repairer.id};
        store.saveScoutCoverage(event.id, rotate, repairer);
        store.saveScoutCoverage(event.id, rotate, repairer);
        const changes = store.getSnapshot().scoutCoverage;
        assertEqual(changes.length, 2);
        assertEqual(changes.at(-1).matches.join(","), "2,3");
        assertScoutThrows(() => store.saveScoutCoverage(event.id, {...rotate, previousId:"cover-relief", operationId:"overlap", fromScout:null, station:"Blue 1", first:2}, repairer), /already covering/);
        const first = scoutSheet.entries[0].data;
        store.prepareScoutingSheet(event.id, "4".repeat(64), repairer);
        store.uploadScoutEntries(event.id, {version:1, eventId:event.id, token:"4".repeat(64), observations:[{...first, id:"competing", cycles:2}]}, repairer);
        const {reviewGroups} = (await import("./src/domain/observationReview.ts")).default;
        const snapshot = store.getSnapshot();
        const group = reviewGroups(snapshot.scoutingSheets, [], event.id).find(group => group.team === 42);
        assertEqual(group.disagreement, true);
        const assign = {kind:"assign", groupId:group.id, operationId:"film-assign", previousId:null, sourceDigest:group.sourceDigest, assigneeId:student.id, note:"Count completed cycles"};
        assertScoutThrows(() => store.recordObservationReview(event.id, assign, student, false), /lead/);
        store.recordObservationReview(event.id, assign, repairer, true);
        const review = {kind:"review", groupId:group.id, operationId:"film-result", previousId:"film-assign", sourceDigest:group.sourceDigest,
          finding:{videoUrl:"https://example.invalid/q1", seconds:87, status:"observed", cycles:1, note:"One completed cycle"}};
        assertScoutThrows(() => store.recordObservationReview(event.id, review, repairer, true), /assigned scout/);
        store.recordObservationReview(event.id, review, student, false);
        store.recordObservationReview(event.id, review, student, false);
        const accept = {kind:"accept", groupId:group.id, operationId:"film-accept", previousId:"film-result", sourceDigest:group.sourceDigest, note:"Checked playback"};
        store.recordObservationReview(event.id, accept, repairer, true);
        assertEqual(store.getSnapshot().observationReviews[0].history.length, 3);
        assertEqual(store.getSnapshot().observationReviews[0].history.at(-1).sourceIds.length, 2);
        assertEqual(store.getSnapshot().scoutingSheets[0].entries[0].data.cycles, 0);

        const file = {version:1, eventId:event.id, token:"3".repeat(64), observations:[first]};
        assertEqual(store.uploadScoutEntries(event.id, file, student), 0);
        const next = {...first, id:"scout-next", match:"Q2", status:"missed", cycles:null};
        assertScoutThrows(() => store.uploadScoutEntries(event.id, {...file, observations:[next, {...first, cycles:3}]}, repairer), /different entry/);
        assertScoutThrows(() => store.uploadScoutEntries(event.id, {...file, observations:[{...first, id:"another-id", match:"Qualification 01"}]}, repairer), /team 42/);
        assertEqual(store.getSnapshot().scoutingSheets[0].entries.length, 1);
        assertScoutThrows(() => store.uploadScoutEntries(event.id, {...file, eventId:"wrong-event"}, repairer), /another event/);
        assertEqual(store.uploadScoutEntries(event.id, {...file, observations:[next]}, repairer), 1);
        pit({...visit, operationId:"visit-42-again"});
        pit({...report, visitId:"visit-42-again", previousId:"visit-42-again", operationId:"answer-3"}, student, false);
        const missed = interviewSources(store.getSnapshot().scoutingSheets, event.id).find(row => row.status === "missed");
        const resolve = {kind:"resolve", visitId:"visit-42-again", previousId:"answer-3", operationId:"resolve-42", comparison:"supports", sourceId:source.id, rationale:"Defense validated the robot's reported role"};
        assertScoutThrows(() => pit({...resolve, sourceId:missed.id}), /inconclusive/);
        pit(resolve);
        assertEqual(store.getSnapshot().pitInterviews.at(-1).history.at(-1).source.match, "Q1");
        const rank = {kind:"rank", operationId:"rank-42", previousId:null, role:"Defense", team:42, position:1, reason:"Consistently slowed opposing cycles"};
        const pick = command => store.recordAllianceSelection(event.id, command, repairer);
        pick(rank);
        pick({...rank, operationId:"rank-9", previousId:"rank-42", team:9, position:2});
        pick({...rank, operationId:"rank-score", previousId:"rank-9", team:42, role:"Scoring"});
        pick({kind:"focus", role:"Scoring", reason:"Need a scoring first partner", operationId:"target-first", previousId:"rank-score"});
        const invited = {kind:"invitation", team:42, outcome:"joinedUs", alliance:"", reason:"Captain confirmed", operationId:"invite-42", previousId:"target-first"};
        pick(invited); pick(invited);
        assertScoutThrows(() => pick({...invited, operationId:"stale-mark"}), /changed/);
        pick({kind:"focus", role:"Defense", reason:"First partner supplies scoring", operationId:"target-second", previousId:"invite-42"});
        const decision = {kind:"invitation", team:9, outcome:"joinedOther", alliance:"Alliance 3", reason:"Observed at field", operationId:"other-9", previousId:"target-second"};
        pick(decision);
        pick({kind:"undo", targetId:"other-9", previousId:"other-9", operationId:"correct-9", reason:"Announcer corrected their number"});
        const {selectionBoard} = (await import("./src/domain/allianceSelection.ts")).default;
        const board = selectionBoard(store.getSnapshot().allianceSelections, event.id);
        assertEqual(board.focus, "defense");
        assertEqual(board.invitations.length, 1);
        assertEqual(board.invitations[0].team, 42);
        assertEqual(board.roles.find(r=>r.role==="defense").ranked[1].team, 9);
        assertEqual(board.history.length, 8);
        pick({...decision, previousId:"correct-9", operationId:"possible-9", outcome:"potentialCaptain", alliance:""});
        pick({...decision, previousId:"possible-9", operationId:"decline-9", outcome:"declinedOther"});
        assertScoutThrows(() => pick({...decision, previousId:"decline-9", operationId:"join-9"}), /previous decision/);
        pick({...decision, previousId:"decline-9", operationId:"captain-9", outcome:"captain"});
        pick({kind:"undo", targetId:"captain-9", previousId:"captain-9", operationId:"correct-captain", reason:"Field announcement corrected"});
        assertEqual(selectionBoard(store.getSnapshot().allianceSelections,event.id).invitations.find(row=>row.team===9).outcome,"declinedOther");
        pick({kind:"focus", role:"scoring", reason:"Check scoring board", operationId:"focus-score", previousId:"correct-captain"});
        pick({kind:"remove", team:42, role:"scoring", reason:"No remaining scoring need", operationId:"remove-score", previousId:"focus-score"});
        const remaining = selectionBoard(store.getSnapshot().allianceSelections,event.id);
        assertEqual(remaining.focus, "");
        assertEqual(remaining.roles.length, 1);
        const startBrief={kind:"start",operationId:"brief-Q12",match:"Q12",alliance:"Red",teams:[42,9,1],positions:["Left","Center","Right"]};
        const signBrief=(command,actor=repairer,lead=true)=>store.recordMatchBrief(event.id,command,actor,lead);
        signBrief(startBrief);
        const proposal={kind:"propose",briefId:"brief-Q12",previousId:"brief-Q12",operationId:"plan-42",team:42,start:0,opening:"Leave zone",role:"Score",contingency:"Defend"};
        signBrief(proposal,student,false);
        signBrief({...proposal,team:9,operationId:"plan-9",previousId:"plan-42",start:0});
        signBrief({...proposal,team:1,operationId:"plan-1",previousId:"plan-9",start:2});
        const confirmation={kind:"confirm",briefId:"brief-Q12",previousId:"plan-1",operationId:"yes-42",team:42,contact:"Driver",method:"Pit conversation"};
        assertScoutThrows(()=>signBrief(confirmation),/distinct starts/);
        signBrief({...proposal,team:9,operationId:"center-9",previousId:"plan-1",start:1});
        signBrief({...confirmation,previousId:"center-9"},student,false);
        signBrief({...confirmation,team:9,operationId:"yes-9",previousId:"yes-42"});
        signBrief({...confirmation,team:1,operationId:"yes-1",previousId:"yes-9"});
        const issue={kind:"issue",briefId:"brief-Q12",previousId:"yes-1",operationId:"queue-brief",queueNote:"Meet at the red gate"};
        assertScoutThrows(()=>signBrief(issue,student,false),/drive lead/);
        signBrief(issue);signBrief(issue);
        signBrief({kind:"replace",briefId:"brief-Q12",previousId:"queue-brief",operationId:"replace-1",team:1,replacement:2,reason:"Field announced replacement"});
        const {briefState}=(await import("./src/domain/matchBrief.ts")).default;
        const brief=store.getSnapshot().matchBriefs[0];
        assertEqual(briefState(brief).issuedId,null);
        assertEqual(briefState(brief).confirmations.length,0);
        assertEqual(briefState(brief).plans.length,2);
        assertEqual(briefState(brief,"queue-brief").teams.join(","),"42,9,1");
        assertEqual(briefState(brief,"queue-brief").confirmations.length,3);
        const metric={id:"metric-"+"a".repeat(24),label:"Scored pieces",kind:"count",unit:"pieces",definition:"Pieces that entered the goal"};
        const formA={operationId:"form-A",previousId:null,title:"Qualification form A",metrics:[metric]};
        store.publishScoutForm(event.id,formA,repairer);
        const keyA="a".repeat(64),keyB="b".repeat(64);
        assertEqual(store.prepareScoutingSheet(event.id,keyA,student).id,"form-A");
        const changed={...metric,id:"metric-"+"b".repeat(24),label:"Attempts",definition:"All attempts, including misses"};
        const formB={operationId:"form-B",previousId:"form-A",title:"Qualification form B",metrics:[metric,changed]};
        assertScoutThrows(()=>store.publishScoutForm(event.id,{...formB,metrics:[{...metric,unit:"seconds"}]},repairer),/frozen/);
        store.publishScoutForm(event.id,formB,repairer);
        assertEqual(store.prepareScoutingSheet(event.id,keyA,student).id,"form-A");
        assertEqual(store.prepareScoutingSheet(event.id,keyB,student).id,"form-B");
        const custom=(token,match,metrics)=>({version:1,eventId:event.id,token,observations:[{id:"row-"+match,match,team:42,status:"observed",cycles:null,note:"",metrics}]});
        assertScoutThrows(()=>store.uploadScoutEntries(event.id,custom(keyA,"Q9",{[changed.id]:9}),repairer),/issued/);
        store.uploadScoutEntries(event.id,custom(keyA,"Q9",{[metric.id]:0}),repairer);
        store.uploadScoutEntries(event.id,custom(keyB,"Q10",{[metric.id]:2,[changed.id]:3}),repairer);
        const {formDesk}=(await import("./src/domain/scoutingForm.ts")).default;
        const forms=formDesk(store.getSnapshot(),event.id);
        assertEqual(forms.readings.filter(row=>row.metric===metric.id).length,2);
        assertEqual(forms.readings.filter(row=>row.metric===changed.id).length,1);
        assertEqual(forms.readings[0].value,0);
        const otherSheet="c".repeat(64);
        store.prepareScoutingSheet(event.id,otherSheet,repairer);
        store.uploadScoutEntries(event.id,custom(otherSheet,"Qualification 9",{[metric.id]:4}),repairer);
        const reviewDomain=(await import("./src/domain/observationReview.ts")).default;
        const contested=reviewDomain.reviewGroups(store.getSnapshot().scoutingSheets,[],event.id).find(g=>g.match==="Q9");
        assertEqual(contested.disagreement,true);
        assertEqual(contested.sources.flatMap(s=>s.measures).map(m=>m.value).sort().join(","),"0,4");
        const basis={groupId:contested.id,sourceDigest:contested.sourceDigest};
        store.recordObservationReview(event.id,{...basis,kind:"assign",operationId:"compare-metrics",previousId:null,assigneeId:student.id,note:"Check goal contacts"},repairer,true);
        const videoFinding={kind:"review",...basis,operationId:"film-metric",previousId:"compare-metrics",finding:{videoUrl:"https://example.org/match",seconds:10,status:"observed",cycles:null,note:"One contact",metrics:{[metric.id]:1}}};
        assertScoutThrows(()=>store.recordObservationReview(event.id,{...videoFinding,finding:{...videoFinding.finding,metrics:{[changed.id]:3}}},student,false),/recorded measure/);
        store.recordObservationReview(event.id,videoFinding,student,false);
        store.recordObservationReview(event.id,{...basis,kind:"accept",operationId:"accept-metric",previousId:"film-metric",note:"Video corroborates one contact"},repairer,true);
        const originalScope=store.getSnapshot();
        const reassigned={...originalScope,projects:originalScope.projects.map(p=>p.projectType==="robot"?{...p,teamId:"other-team"}:p)};
        assertScoutThrows(()=>formDesk(reassigned,event.id),/original competition/);
        const reliefAfterMiss = {...rotate, previousId:"cover-relief", operationId:"cover-backup", first:2, last:2, fromScout:repairer.id, toScout:student.id};
        store.saveScoutCoverage(event.id, reliefAfterMiss, repairer);
        assertEqual(store.getSnapshot().scoutCoverage.at(-1).matches.join(","), "2");
        const pass = {kind:"pass", operationId:"q2-pass", matchId:"Q2", check:0, previousId:null};
        const {throws} = await import("node:assert/strict");
        throws(() => store.recordTurnaround(event.id, pass, student.id), /Resolve the open defect/);
        store.recordTurnaround(event.id, {kind:"repair", operationId:"repair", matchId:"Q1", check:0, previousId:"fail", note:"Refastened strap"}, repairer.id);
        throws(() => store.recordTurnaround(event.id, pass, student.id), /Resolve the open defect/);
        store.recordTurnaround(event.id, {kind:"verify", operationId:"verify", matchId:"Q1", check:0, previousId:"repair", note:"Pull check passed"}, student.id);
        store.recordTurnaround(event.id, pass, student.id);
        await tx.commit();
      } finally { tx.release(); }
      const reopenedSelection=store.createPlatformStore().run(()=>store.getSnapshot().allianceSelections);
      if (reopenedSelection?.at(-1)?.id !== "remove-score") throw new Error("Signed alliance selections did not survive a store restart");
      if (store.createPlatformStore().run(() => store.getSnapshot().tasks[0].title) !== "Development durable command") throw new Error("Development commit did not survive restart");
    `, "development");
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
});

test("failed production persistence does not publish staged state", () => {
  const impossiblePath = "/dev/null/platform-snapshot.json";
  const result = runProductionStoreScript(impossiblePath, `
    const imported = await import("./src/data/store.ts");
    const store = imported.default ?? imported;
    const transaction = await store.acquireSnapshotMutation();
    transaction.enter();
    store.createProject({
        name: "Rejected durable project",
        seasonId: "default-season",
        projectType: "operations",
        description: "Must not reach global memory",
        status: "active",
    });
    try {
      await transaction.commit();
    } catch {
      // Expected persistence failure.
    } finally {
      transaction.release();
    }
    process.stdout.write(store.getProjects().some((item) => item.name === "Rejected durable project") ? "published" : "not-published");
    process.exit(0);
  `);
  assert.equal(result, "not-published");
});

test("durable startup rejects malformed and incompatible snapshots without changing or archiving them", () => {
  const directory = mkdtempSync(join(tmpdir(), "meco-platform-invalid-snapshot-"));
  const snapshotPath = join(directory, "platform-snapshot.json");
  const invalidSnapshots = [
    "{not-json}\n",
    JSON.stringify({ snapshotSchemaVersion: 0, tasks: [{ id: "legacy-task" }] }),
  ];
  try {
    for (const original of invalidSnapshots) {
      writeFileSync(snapshotPath, original, "utf8");
      runProductionStoreScript(snapshotPath, "", "development", 1);
      assert.equal(readFileSync(snapshotPath, "utf8"), original);
      assert.deepEqual(readdirSync(directory), ["platform-snapshot.json"]);
    }
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
});

test("atomic acquisition persists all linked records or rolls back the entire durable commit", () => {
  const directory = mkdtempSync(join(tmpdir(), "meco-acquisition-persistence-"));
  const snapshotPath = join(directory, "snapshot.json");
  const submit = `
    const { default: assert } = await import("node:assert/strict");
    const imported = await import("./src/data/store.ts"); const store = imported.default ?? imported;
    const helper = await import("./src/routes/helpers/partAcquisition.ts");
    const schemas = await import("./src/routes/routeSchemas.ts");
    const before = store.getSnapshot();
    const subsystem = before.subsystems.find(item => before.projects.some(project => project.id === item.projectId && project.projectType === "robot"));
    const prepared = (helper.default ?? helper).preparePartAcquisition((schemas.default ?? schemas).partDefinitionSchema.parse({
      name: "Durable acquisition", revision: "A", type: "custom", defaultAcquisitionMethod: "purchase-cots",
      acquisition: { method: "purchase-cots", subsystemId: subsystem.id, workTypeId: "robot:planning", ownerId: "ava", mentorId: "marco", dueDate: "2026-10-01" },
    }), "priya");
    assert.ok(!prepared.error);
    const transaction = await store.acquireSnapshotMutation(); transaction.enter();
    const result = store.createPartDefinitionWithAcquisition(prepared.definition, prepared.plan, { actorMemberId: "marco", requestId: "atomic-proof" });
    assert.equal(transaction.hasChanges(), true);
    try {
      await transaction.commit(); transaction.release();
      process.stdout.write(JSON.stringify({ definitionId: result.item.id, acquisitionId: result.purchaseItem.id, taskId: result.task.id }));
    } catch {
      transaction.release();
      assert.equal(store.getSnapshot(), before);
      process.stdout.write("rolled-back");
    }
  `;
  try {
    const ids = JSON.parse(runProductionStoreScript(snapshotPath, submit));
    const restored = JSON.parse(runProductionStoreScript(snapshotPath, `
      const imported = await import("./src/data/store.ts"); const store = imported.default ?? imported;
      const snapshot = store.getSnapshot();
      process.stdout.write(JSON.stringify({
        definition: snapshot.partDefinitions.find(item => item.id === ${JSON.stringify(ids.definitionId)}),
        acquisition: snapshot.purchaseItems.find(item => item.id === ${JSON.stringify(ids.acquisitionId)}),
        task: snapshot.tasks.find(item => item.id === ${JSON.stringify(ids.taskId)}),
        audits: snapshot.actions.filter(item => item.requestId === "atomic-proof"),
      }));
    `));
    assert.equal(restored.acquisition.partDefinitionId, restored.definition.id);
    assert.equal(restored.task.id, restored.acquisition.taskId);
    assert.equal(restored.audits.length, 3);
    assert.equal(runProductionStoreScript("/dev/null/acquisition.json", submit), "rolled-back");
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
});

test("development apps sharing a durable snapshot coordinate sequential and concurrent HTTP writes", () => {
  const directory = mkdtempSync(join(tmpdir(), "meco-shared-durable-owner-"));
  const path = join(directory, "snapshot.json");
  try {
    runProductionStoreScript(path, `
      process.env.API_RATE_LIMIT_MAX_REQUESTS = "1000";
      const appModule = await import("./src/app.ts"); const { buildApp } = appModule.default ?? appModule;
      const mobileModule = await import("./test/helpers/mobileSessionMemoryStore.ts"); const { MobileSessionMemoryStore } = mobileModule.default ?? mobileModule;
      const webModule = await import("./test/helpers/webSessionMemoryStore.ts"); const { MemoryWebSessionStore } = webModule.default ?? webModule;
      const serviceModule = await import("./src/auth/mobileSessionService.ts"); const { MobileSessionService } = serviceModule.default ?? serviceModule;
      const storeModule = await import("./src/data/store.ts"); const store = storeModule.default ?? storeModule;
      const cadModule = await import("./src/cad/cadStore.ts"); const { createCadRuntimeStore } = cadModule.default ?? cadModule;
      const mobileSessionStore = new MobileSessionMemoryStore();
      const first = await buildApp({ mobileSessionStore, webSessionStore: new MemoryWebSessionStore(), cadStore: createCadRuntimeStore(), userPreferencesPath: ${JSON.stringify(join(directory, "first-preferences.json"))} });
      const second = await buildApp({ mobileSessionStore, webSessionStore: new MemoryWebSessionStore(), cadStore: createCadRuntimeStore(), userPreferencesPath: ${JSON.stringify(join(directory, "second-preferences.json"))} });
      first.log.level = "silent"; second.log.level = "silent";
      try {
        const snapshot = store.getSnapshot();
        const mentor = snapshot.members.find(member => member.role === "mentor");
        const session = await new MobileSessionService(mobileSessionStore).create({ accountId: mentor.id, authProvider: "email", email: mentor.email, name: mentor.name, picture: null, hostedDomain: "mecorobotics.org", role: "mentor", taskSubteamIds: [] }, "shared-owner-test", "Tests");
        const headers = { authorization: "Bearer " + session.token };
        const student = snapshot.members.find(member => member.role === "student");
        const studentSession = await new MobileSessionService(mobileSessionStore).create({ accountId: student.id, authProvider: "email", email: student.email, name: student.name, picture: null, hostedDomain: "mecorobotics.org", role: "student", taskSubteamIds: [] }, "traveler-operator-test", "Tests");
        const retros = await import("./test/helpers/retrospectiveHandoff.ts");
        await (retros.default ?? retros).verifyStudentRetrospective(first,student.id,{ authorization:"Bearer "+studentSession.token });
        const spares = await import("./test/helpers/eventSpareHandoff.ts");
        await (spares.default ?? spares).verifyEventSpares(first, second, headers);
        const handoff = await import("./test/helpers/batchTravelerHandoff.ts");
        await (handoff.default ?? handoff).verifyBatchTravelerHandoff(first, second, headers, { authorization: "Bearer " + studentSession.token });
        const driveEvidence = await import("./test/helpers/driveEvidenceHandoff.ts");
        await (driveEvidence.default ?? driveEvidence).verifyDriveEvidence(first, headers);
        const [a,b] = snapshot.tasks.slice(0, 2);
        const patch = async (app, id, payload) => {
          const response = await app.inject({ method: "PATCH", url: "/api/tasks/" + id, headers, payload });
          if (response.statusCode !== 200) throw new Error(response.body);
        };
        await patch(first, a.id, { title: "Sequential first app" });
        await patch(second, b.id, { title: "Sequential second app" });
        await Promise.all([patch(first, a.id, { summary: "Concurrent first app" }), patch(second, b.id, { summary: "Concurrent second app" })]);
        for (const app of [first, second]) {
          const response = await app.inject({ method: "GET", url: "/api/bootstrap", headers });
          const tasks = response.json().tasks;
          if (tasks.find(task => task.id === a.id)?.title !== "Sequential first app" || tasks.find(task => task.id === b.id)?.title !== "Sequential second app") throw new Error("An app lost a committed write");
        }
        const revision = await import("./test/helpers/revisionDispositionHandoff.ts");
        await (revision.default ?? revision).verifyRevisionHandoff(first, second, headers, mobileSessionStore);
        const release = await import("./test/helpers/fabricationHandoff.ts");
        await (release.default ?? release).verifyFabricationHandoff(first, second, headers);
        const pairing = await import("./test/helpers/machinePairingHandoff.ts");
        await (pairing.default ?? pairing).verifyMachinePairing(first, second, headers, mentor.id, mobileSessionStore);
        const succession = await import("./test/helpers/studentSuccessionHandoff.ts");
        await (succession.default ?? succession).verifyStudentSuccession(first,mentor,student,headers,{authorization:"Bearer "+studentSession.token});
        const fs = await import("node:fs");
        fs.writeFileSync(${JSON.stringify(join(directory, "result.json"))}, JSON.stringify([a.id,b.id]));
      } finally { await first.close(); await second.close(); }
    `, "development");
    const taskIds = JSON.parse(readFileSync(join(directory, "result.json"), "utf8"));
    runProductionStoreScript(path, `
      const imported = await import("./src/data/store.ts"); const store = imported.default ?? imported;
      const owner = store.createPlatformStore();
      const duty = owner.run(() => store.getSnapshot().studentHandoffs?.find(row => row.id === "season-inventory"));
      if (!duty || duty.history.at(-1).command.kind !== "resolve" || !duty.history.at(-3).proofLabel.includes("counted")) throw new Error("Lost signed demonstration, transfer or exception closure after restart.");
      const spares = owner.run(() => store.eventSpareSheet("mat-m3-hardware"));
      if (spares.onHand !== 1 || spares.available !== 0 || spares.records[0]?.history.length !== 4) throw new Error("Lost event spare handoff.");
      const changes = owner.run(() => store.revisionSheet("pd-swerve-encoder-bracket").changes);
      if (changes.at(-1)?.history.length !== 4 || changes.at(-1)?.toRevision !== "C-review") throw new Error("Lost revision disposition after restart.");
      const driveRun = owner.run(() => store.getSnapshot().driveEvidenceReviews?.find(review => review.id === "sync")?.history.at(-1)?.trial);
      if (driveRun?.value !== 2.7 || driveRun?.unit !== "s" || driveRun.setup !== "Lift") throw new Error("Lost signed drive follow-up across restart.");
      const released = owner.run(() => store.fabricationSheet("manufacture-tablet-bracket-cut"));
      if (released.history.length !== 6 || released.lots[0]?.accepted !== 2 || released.lots[1]?.allocated !== 5 || released.lots[1]?.rejected !== 1 || released.receipts[0]?.available !== 0) throw new Error("Lost external drawing packet or inspection history.");
      const shopBookings = owner.run(() => store.getSnapshot().shopAppointments);
      if (shopBookings?.length !== 4 || !shopBookings.some(row => row.withdrawal?.reason === "Pit repair has priority")) throw new Error("Shop appointment or withdrawal missing after restart.");
      const pairing = owner.run(() => store.getSnapshot().machinePairings?.find(row => row.taskId === "manufacture-guard-cnc"));
      const revocation = owner.run(() => store.getSnapshot().machineQualifications?.at(-1));
      if (pairing?.operatorId !== "lucas" || pairing?.supervisorId !== "riley" || revocation?.level !== "revoked" || revocation?.memberId !== "riley") throw new Error("Machine pairing and revocation were not recovered.");
      const replay = owner.run(() => store.recordBatchMovement("manufacture-guard-cnc", { kind: "move", version: 0, stage: 0, source: "waiting", advance: 2, rework: 1, scrap: 1, note: "Burr and bent blank", operationId: "shift-1" }, null));
      if (replay.finished !== 3 || replay.scrapped !== 1 || replay.history.length !== 3) throw new Error("Restart lost or duplicated the manufacturing handoff.");
      const saved = owner.run(() => store.getSnapshot().tasks.filter(task => ${JSON.stringify(taskIds)}.includes(task.id)));
      if (JSON.stringify(saved.map(task => task.title)) !== JSON.stringify(["Sequential first app", "Sequential second app"]) || JSON.stringify(saved.map(task => task.summary)) !== JSON.stringify(["Concurrent first app", "Concurrent second app"])) throw new Error("Concurrent dev writes were not recovered");
    `, "development");
    const restored = JSON.parse(readFileSync(path, "utf8")).tasks.filter((task: { id: string }) => taskIds.includes(task.id));
    assert.deepEqual(restored.map((task: { title: string }) => task.title), ["Sequential first app", "Sequential second app"]);
    assert.deepEqual(restored.map((task: { summary: string }) => task.summary), ["Concurrent first app", "Concurrent second app"]);
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
});

test("task QA requests and their task transition survive restart or roll back as one durable command", () => {
  const directory = mkdtempSync(join(tmpdir(), "meco-task-qa-request-"));
  const path = join(directory, "snapshot.json");
  const request = `
    const imported = await import("./src/data/store.ts"); const store = imported.default ?? imported;
    const before = JSON.stringify(store.getSnapshot());
    const transaction = await store.acquireSnapshotMutation(); transaction.enter();
    const source = store.getSnapshot(); const task = source.tasks[0];
    store.updateTask(task.id, { status: "in-progress" });
    const input = { projectId: task.projectId, targetRefs: [{ kind: "task", id: task.id }], subject: "Durable task QA request", mentorId: source.members.find(member => member.role === "mentor").id };
    const created = store.createQaRequest(input);
    const staged = store.getSnapshot();
    if (staged.tasks.find(record => record.id === task.id).status !== "waiting-for-qa") throw new Error("Task transition was not staged with request");
    let failed = false;
    try { await transaction.commit(); } catch { failed = true; } finally { transaction.release(); }
    if (failed) {
      if (JSON.stringify(store.getSnapshot()) !== before) throw new Error("Failed request published partial state");
      process.stdout.write("rolled-back");
    } else {
      const published = store.getSnapshot();
      const retry = await store.acquireSnapshotMutation(); retry.enter();
      const same = store.createQaRequest(input);
      if (same.id !== created.id || retry.hasChanges()) throw new Error("Retry created duplicate state");
      await retry.commit(); retry.release();
      if (store.getSnapshot() !== published) throw new Error("Retry republished state");
      process.stdout.write(JSON.stringify({ id: created.id, taskId: task.id, mentorId: created.mentorId }));
    }
  `;
  try {
    const saved = JSON.parse(runProductionStoreScript(path, request));
    const restored = JSON.parse(runProductionStoreScript(path, `
      const imported = await import("./src/data/store.ts"); const store = imported.default ?? imported;
      const snapshot = store.getSnapshot();
      process.stdout.write(JSON.stringify({ request: snapshot.qaRequests.find(record => record.id === ${JSON.stringify(saved.id)}), task: snapshot.tasks.find(record => record.id === ${JSON.stringify(saved.taskId)}) }));
    `));
    assert.equal(restored.request.mentorId, saved.mentorId);
    assert.equal(restored.task.mentorId, saved.mentorId);
    assert.equal(restored.task.status, "waiting-for-qa");
    assert.equal(runProductionStoreScript("/dev/null/task-qa-request.json", request), "rolled-back");
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
});
