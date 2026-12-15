import assert from "node:assert/strict";
import { getSnapshot, recordRetrospective } from "../../src/data/store";
import { applyRetrospective, retrospectiveRecord, retrospectiveSheet, type RetroCommand } from "../../src/domain/eventRetrospective";

export function exerciseRetrospectiveHandoff() {
  const projectId = "project-robot-2026";
  const context = retrospectiveSheet(getSnapshot(), projectId);
  const [owner, verifier] = context.crew;
  const [source, firstTarget, nextTarget] = context.events.filter(event => event.date < new Date().toISOString().slice(0,10));
  assert.ok(source && firstTarget && nextTarget);
  const sign = (command: RetroCommand, actor = owner) => recordRetrospective(projectId, command, actor, false);
  const opening: RetroCommand = { kind: "open", operationId: "retro-opening", eventId: source.id,
    nextEventId:firstTarget.id, workLogId:context.workLogs[0].id, logContext:"Shop log records the replacement sensor.",
    ownerId:owner.id, issue:"A spare sensor was omitted", change:"Revise cart check",check:"Inspect the actual spare at load-in" };
  const state=getSnapshot();
  const day="2025-10-10";
  function onSameDay(time:string, zone="Z") {
    return {...state,milestones:state.milestones.map(e=>e.id===source.id?{...e,startAt:day+"T09:00:00"+zone,endAt:null}:e.id===firstTarget.id?{...e,startAt:day+"T"+time+zone,endAt:null}:e)};
  }
  assert.equal(applyRetrospective(onSameDay("18:00:00"),projectId,opening,owner,false).history[0].target?.startAt,day+"T18:00:00Z");
  for(const zone of ["","+02:00","Z"]){
    const eventRecord=applyRetrospective(onSameDay("18:00:00",zone),projectId,opening,owner,false);
    assert.equal(retrospectiveRecord.parse(JSON.parse(JSON.stringify(eventRecord))).source.startAt,day+"T09:00:00"+zone);
  }
  assert.throws(()=>applyRetrospective(onSameDay("08:00:00"),projectId,opening,owner,false),/later project event/);
  sign(opening); sign(opening);
  const link = { actionId:opening.operationId,previousId:opening.operationId };
  const implementation: RetroCommand = { kind:"implement",operationId:"retro-change",...link,evidence:"Cart list revised",lineId:null,manifestRevision:null };
  assert.throws(()=>sign(implementation,verifier),/assigned owner/);
  sign(implementation);
  // Simulate a canceled event without mutating fixture events used by the other durable workflows.
  const snapshot=getSnapshot();
  const canceled={...snapshot,milestones:snapshot.milestones.filter(event=>event.id!==firstTarget.id)};
  const replacement: RetroCommand = {kind:"reschedule",operationId:"retro-new-plan",actionId:opening.operationId,previousId:implementation.operationId,
    ownerId:verifier.id,nextEventId:nextTarget.id,reason:"Event canceled",change:"Use new cart checklist",check:"Verify the sensor handoff"};
  assert.equal(applyRetrospective(canceled,projectId,replacement,owner,false).history.at(-1)?.target?.id,nextTarget.id);
  sign(replacement);
  assert.throws(()=>sign({kind:"verify",actionId:opening.operationId,previousId:replacement.operationId,operationId:"retro-premature",outcome:"effective",evidence:"No implementation yet"},verifier),/implemented change/);
  sign({...implementation,operationId:"retro-second-implementation",previousId:replacement.operationId},verifier);
  sign({kind:"verify",operationId:"retro-event-check",actionId:opening.operationId,previousId:"retro-second-implementation",outcome:"recurred",evidence:"Sensor was still missing"},owner);
}

export async function verifyStudentRetrospective(app: import("fastify").FastifyInstance, actorId:string, headers:{authorization:string}) {
  const url="/api/event-retrospectives/project-robot-2026";
  const get=await app.inject({method:"GET",url,headers});
  assert.equal(get.statusCode,200,get.body);
  const sheet=get.json();
  assert.equal(sheet.actorId,actorId);
  const [first,target]=sheet.events.filter((e:{date:string})=>e.date < new Date().toISOString().slice(0,10));
  const payload:RetroCommand={kind:"open",operationId:"http-student-retro",eventId:first.id,nextEventId:target.id,ownerId:actorId,workLogId:sheet.workLogs[0].id,
    logContext:"The post-event shop log documented the problem.",issue:"Missing sensor",change:"Label the cart",check:"Check the cart at the next event"};
  const result=await app.inject({method:"POST",url,headers,payload});assert.equal(result.statusCode,200,result.body);
  const implemented=await app.inject({method:"POST",url,headers,payload:{kind:"implement",actionId:payload.operationId,previousId:payload.operationId,operationId:"http-student-implementation",evidence:"The assigned student labeled the cart",lineId:null,manifestRevision:null}});
  assert.equal(implemented.statusCode,200,implemented.body);
}
