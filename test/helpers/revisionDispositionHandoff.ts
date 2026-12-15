import assert from "node:assert/strict";
import type { FastifyInstance } from "fastify";
import { MobileSessionService } from "../../src/auth/mobileSessionService";
import type { MobileSessionStore } from "../../src/auth/mobileSessionStoreTypes";
import { getSnapshot } from "../../src/data/store";

export async function verifyRevisionHandoff(first: FastifyInstance, second: FastifyInstance, headers: { authorization: string }, sessions: MobileSessionStore) {
  const partId = "pd-swerve-encoder-bracket", taskId = "manufacture-frame-weldment";
  const task = getSnapshot().tasks.find(row => row.id === taskId)!;
  const worker = getSnapshot().members.find(row => row.id === "lucas")!;
  const token = await new MobileSessionService(sessions).create({ accountId: worker.id, authProvider: "email", email: worker.email, name: worker.name, picture: null, hostedDomain: "mecorobotics.org", role: "student", taskSubteamIds: [] }, "revision-test", "Test");
  const student = { authorization: "Bearer " + token.token };
  const instanceIds = new Set(getSnapshot().partInstances.filter(row => row.partDefinitionId === partId).map(row => row.id));
  const completed = getSnapshot().tasks.filter(row => row.status === "complete" && row.partInstanceIds.some(id => instanceIds.has(id)));
  for (const row of completed) {
    const reopen = await first.inject({ method: "PATCH", url: "/api/tasks/" + row.id, headers, payload: {status:"in-progress"} });
    assert.equal(reopen.statusCode, 200, reopen.body);
  }
  const drawing = await first.inject({method:"POST",url:"/api/artifacts",headers,payload:{projectId:task.projectId,title:"Revision impact shop drawing",kind:"document",status:"published",uri:"https://example.org/fixture",targetRefs:[{kind:"task",id:taskId}]}});
  assert.equal(drawing.statusCode,201,drawing.body);
  const fileId = drawing.json().item.id;
  const taskEdit = await first.inject({ method: "PATCH", url: "/api/tasks/" + taskId, headers, payload: { status: "not-started",
    manufacturingDetails: { ...task.manufacturingDetails!, fulfillmentSource:"outsourced",fileArtifactIds:[fileId],part: {kind: "part-definition", partDefinitionId: partId} } } });
  assert.equal(taskEdit.statusCode, 200, taskEdit.body);
  const releaseUrl = "/api/tasks/" + taskId + "/fabrication-releases";
  const releaseSheet = await first.inject({url:releaseUrl,headers});
  const issued = await first.inject({method:"POST",url:releaseUrl,headers,payload:{kind:"issue",operationId:"disposition-release",previousId:null,basis:releaseSheet.json().basis,recipient:"Fixture sponsor",instructions:"Release frame job",keepUnderPriorRevision:0,fileHashes:{[fileId]:"a".repeat(64)}}});
  assert.equal(issued.statusCode,200,issued.body);
  const tested = await first.inject({method: "POST", url: "/api/test-results", headers, payload: {projectId: task.projectId,
    targetRefs: [{kind:"task",id:taskId}], title:"Bench fit before change", status:"pass"}});
  assert.equal(tested.statusCode, 201, tested.body);
  assert.equal(tested.json().item.targetRevisions[partId], getSnapshot().partDefinitions.find(part => part.id === partId)!.revision);
  assert.deepEqual(tested.json().item.inspectedPartInstanceIds, []);
  const partUrl = "/api/part-definitions/" + partId;
  const update = await second.inject({ method: "PATCH", url: partUrl, headers, payload: { revision: "C-review" } });
  assert.equal(update.statusCode, 200, update.body);
  const url = "/api/revision-dispositions/" + partId;
  const sheet = (await first.inject({url,headers})).json();
  const change = sheet.changes.at(-1);
  assert.match(change.targets.find((row: {id:string})=>row.id==="job:"+taskId).context,/outstanding on released drawing/);
  const fitted = "instance:pi-swerve-encoder-bracket-front-left";
  assert.ok(change.targets.some((row: {id: string}) => row.id === fitted));
  assert.ok(change.targets.find((row: {id: string}) => row.id === "job:" + taskId).priorEvidence.some((row: {id: string}) => row.id === tested.json().item.id));
  const send = (app: FastifyInstance, payload: object, auth = headers) => app.inject({ method: "POST", url, headers: auth, payload });
  const accept = { kind: "decide", changeId: change.id, targetId: fitted, previousId: null, operationId: "accept-fitted", decision: "accept", ownerId: null, rationale: "Measured clearance on installed assembly." };
  assert.equal((await send(first, accept, student)).statusCode, 403);
  assert.equal((await send(first, accept)).statusCode, 200);
  const decision = { ...accept, targetId: "job:" + taskId, operationId: "rework-batch", decision: "rework", ownerId: worker.id };
  const race = await Promise.all([send(first, decision), send(second, {...decision, operationId: "other-disposition"})]);
  assert.deepEqual(race.map(row => row.statusCode).sort(), [200,409]);
  const signedId = race[0].statusCode === 200 ? decision.operationId : "other-disposition";
  const done = {kind: "complete", previousId: signedId, changeId: change.id, targetId: decision.targetId, operationId: "batch-fixed", evidence: "Measured the revised bore."};
  assert.equal((await send(first, done)).statusCode,403);
  const completedWork = await send(second, done, student);
  assert.equal(completedWork.statusCode,200,completedWork.body);
  const verify = { ...done, kind: "verify", previousId: done.operationId, operationId: "check-batch", accepted: true };
  assert.equal((await send(first, verify, student)).statusCode,403);
  assert.equal((await send(first, verify)).statusCode,200);
  assert.equal((await send(second, verify)).statusCode,200);
  const final = (await second.inject({url,headers})).json().changes.at(-1);
  assert.equal(final.history.length, 4);
  assert.equal(final.targets.find((row: {id:string}) => row.id === decision.targetId).status, "closed");
}
