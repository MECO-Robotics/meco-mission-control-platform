import assert from "node:assert/strict";
import type { FastifyInstance } from "fastify";
import { getSnapshot } from "../../src/data/store";
import { applySuccession, type SuccessionCommand } from "../../src/domain/studentSuccession";

export async function verifyStudentSuccession(
  app: FastifyInstance,
  mentor: { id: string; seasonId: string },
  student: { id: string },
  managerHeaders: { authorization: string },
  studentHeaders: { authorization: string },
) {
  const path = "/api/student-handoffs/" + mentor.seasonId;
  const sign = async (
    cmd: SuccessionCommand,
    headers = managerHeaders,
    expected = 200,
  ) => {
    const res = await app.inject({
      method: "POST",
      url: path,
      headers,
      payload: cmd,
    });
    assert.equal(res.statusCode, expected, res.body);
    return res.json();
  };
  const plan: SuccessionCommand = {
    kind: "plan",
    operationId: "season-inventory",
    fromSeasonId: mentor.seasonId,
    outgoingId: mentor.id,
    successorId: student.id,
    duty: "Pit inventory lead",
    procedure: "Count the shelf and resolve differences",
    criterion: "Independently reconcile a signed bin count",
    exception: "One bin label still needs replacement",
  };
  await sign(plan, studentHeaders, 403);
  await sign(plan);
  const link = { handoffId: plan.operationId, previousId: plan.operationId };
  const demo: SuccessionCommand = {
    ...link,
    kind: "demonstrate",
    operationId: "student-run",
    proof: "observed",
    sourceId: null,
    evidence: "Completed the inventory handoff with the witness.",
  };
  await sign(demo, managerHeaders, 403);
  await sign(demo, studentHeaders);
  const assessment: SuccessionCommand = {
    ...link,
    kind: "assess",
    operationId: "needs-practice",
    previousId: demo.operationId,
    outcome: "practice",
    observation: "Count again without prompting.",
  };
  await sign(assessment, studentHeaders, 403);
  await sign(assessment);
  const countPath = "/api/materials/mat-m3-hardware/counts";
  const sheet = (
    await app.inject({ method: "GET", url: countPath, headers: studentHeaders })
  ).json();
  const counted = await app.inject({
    method: "POST",
    url: countPath,
    headers: studentHeaders,
    payload: {
      operationId: "succession-actual-count",
      previousCountId: sheet.previousCountId,
      previousMovementId: sheet.previousMovementId,
      location: sheet.material.location,
      unit: sheet.material.unit,
      countedQuantity: sheet.material.onHandQuantity,
      note: "Inventory lead demonstration",
    },
  });
  assert.equal(counted.statusCode, 200, counted.body);
  const physical: SuccessionCommand = {
    ...demo,
    previousId: assessment.operationId,
    operationId: "recount",
    proof: "stock-count",
    sourceId: counted.json().item.id,
  };
  await sign(physical, studentHeaders, 409);
  const approval = await app.inject({
    method: "POST",
    url: countPath + "/" + physical.sourceId + "/approve",
    headers: managerHeaders,
  });
  assert.equal(approval.statusCode, 200, approval.body);
  await sign(physical, studentHeaders);
  const transfer: SuccessionCommand = {
    ...assessment,
    previousId: physical.operationId,
    operationId: "transfer",
    outcome: "transfer",
    observation: "Observed independent count against the signed quantity",
  };
  const saved = await sign(transfer);
  assert.deepEqual(saved, await sign(transfer));
  const desk = (
    await app.inject({ method: "GET", url: path, headers: studentHeaders })
  ).json();
  const duty = desk.handoffs.find(
    (r: { id: string }) => r.id === plan.operationId,
  );
  assert.ok(duty.transferred && duty.pendingException);
  assert.match(duty.history.at(-2).proofLabel, /counted/);
  const resolution: SuccessionCommand = {
    ...link,
    kind: "resolve",
    operationId: "resolved",
    previousId: transfer.operationId,
    resolution: "Printed and independently read the replacement bin label.",
  };
  await sign(
    { ...resolution, previousId: demo.operationId },
    studentHeaders,
    409,
  );
  const closed=await sign(resolution, studentHeaders);
  const original=getSnapshot();
  const source=original.seasons.find(s=>s.id===mentor.seasonId)!;
  const nextSeason={...source,id:"next-handoff-season",startDate:"2031-01-01"};
  const nominee={...original.members.find(m=>m.role==="student")!,id:"next-student",seasonId:nextSeason.id};
  const workspace={...original,seasons:[...original.seasons.map(s=>s.id===source.id?{...s,startDate:"2030-01-01"}:s),nextSeason],members:[...original.members,nominee],studentHandoffs:[saved.item]};
  const carry={...plan,operationId:"next-season-transfer",successorId:nominee.id,exception:""};
  const witness={id:mentor.id,name:"Witness"};
  assert.throws(()=>applySuccession(workspace,nextSeason.id,carry,witness,true),/current holder/);
  assert.throws(()=>applySuccession(workspace,nextSeason.id,{...carry,outgoingId:student.id},witness,true),/Resolve the carried exception/);
  assert.equal(applySuccession({...workspace,studentHandoffs:[closed.item]},nextSeason.id,{...carry,outgoingId:student.id},witness,true).outgoing.id,student.id);

}
