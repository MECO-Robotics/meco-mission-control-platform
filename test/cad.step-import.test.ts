import assert from "node:assert/strict";
import { test } from "node:test";

import { resetCadRuntimeStore, setCadRuntimeStoreFinalizeFailureForTest } from "../src/cad/cadStore";
import { getSnapshot } from "../src/data/store";
import { withIntegrationApp } from "./helpers/appIntegrationHarness";

function stepEntityFixture(options?: {
  multipleTopLevel?: boolean;
  repeatedPart?: boolean;
  flat?: boolean;
  duplicateNames?: boolean;
  assemblyUsageEntityType?: string;
  includeOccurrenceRelationshipMetadata?: boolean;
  quantifiedQuantity?: number;
}) {
  const assemblyUsageEntityType = options?.assemblyUsageEntityType ?? "NEXT_ASSEMBLY_USAGE_OCCURRENCE";
  const usageQuantityArg = assemblyUsageEntityType === "QUANTIFIED_ASSEMBLY_COMPONENT_USAGE" ? ",#200" : "";
  const products = [
    "#1=PRODUCT('MAIN ASSEMBLY','', '', (#900));",
    "#2=PRODUCT_DEFINITION_FORMATION_WITH_SPECIFIED_SOURCE('1','',#1,.NOT_KNOWN.);",
    "#3=PRODUCT_DEFINITION('design','',#2,#901);",
    "#4=PRODUCT('Shooter Assembly','', '', (#900));",
    "#5=PRODUCT_DEFINITION_FORMATION_WITH_SPECIFIED_SOURCE('1','',#4,.NOT_KNOWN.);",
    "#6=PRODUCT_DEFINITION('design','',#5,#901);",
    "#7=PRODUCT('Flywheel Assembly','', '', (#900));",
    "#8=PRODUCT_DEFINITION_FORMATION_WITH_SPECIFIED_SOURCE('1','',#7,.NOT_KNOWN.);",
    "#9=PRODUCT_DEFINITION('design','',#8,#901);",
    "#10=PRODUCT('Spacer','', '', (#900));",
    "#11=PRODUCT_DEFINITION_FORMATION_WITH_SPECIFIED_SOURCE('1','',#10,.NOT_KNOWN.);",
    "#12=PRODUCT_DEFINITION('design','',#11,#901);",
  ];

  if (options?.multipleTopLevel) {
    products.push(
      "#13=PRODUCT('Drivetrain Assembly <1>','', '', (#900));",
      "#14=PRODUCT_DEFINITION_FORMATION_WITH_SPECIFIED_SOURCE('1','',#13,.NOT_KNOWN.);",
      "#15=PRODUCT_DEFINITION('design','',#14,#901);",
      "#16=PRODUCT('Conveyer Assembly <1>','', '', (#900));",
      "#17=PRODUCT_DEFINITION_FORMATION_WITH_SPECIFIED_SOURCE('1','',#16,.NOT_KNOWN.);",
      "#18=PRODUCT_DEFINITION('design','',#17,#901);",
      "#22=PRODUCT('Wheel','', '', (#900));",
      "#23=PRODUCT_DEFINITION_FORMATION_WITH_SPECIFIED_SOURCE('1','',#22,.NOT_KNOWN.);",
      "#24=PRODUCT_DEFINITION('design','',#23,#901);",
      "#25=PRODUCT('Belt','', '', (#900));",
      "#26=PRODUCT_DEFINITION_FORMATION_WITH_SPECIFIED_SOURCE('1','',#25,.NOT_KNOWN.);",
      "#27=PRODUCT_DEFINITION('design','',#26,#901);",
    );
  }

  if (options?.duplicateNames) {
    products.push(
      "#19=PRODUCT('Spacer','', '', (#900));",
      "#20=PRODUCT_DEFINITION_FORMATION_WITH_SPECIFIED_SOURCE('1','',#19,.NOT_KNOWN.);",
      "#21=PRODUCT_DEFINITION('design','',#20,#901);",
    );
  }

  const edges = options?.flat
    ? []
    : [
        `#100=${assemblyUsageEntityType}('NAUO1','Shooter Assembly <1>','',#3,#6,$${usageQuantityArg});`,
        `#101=${assemblyUsageEntityType}('NAUO2','Flywheel Assembly <1>','',#6,#9,$${usageQuantityArg});`,
        `#102=${assemblyUsageEntityType}('NAUO3','Spacer <1>','',#9,#12,$${usageQuantityArg});`,
        ...(options?.repeatedPart
          ? [`#103=${assemblyUsageEntityType}('NAUO4','Spacer <2>','',#9,#12,$${usageQuantityArg});`]
          : []),
        ...(options?.multipleTopLevel
          ? [
              `#104=${assemblyUsageEntityType}('NAUO5','Drivetrain Assembly <1>','',#3,#15,$${usageQuantityArg});`,
              `#105=${assemblyUsageEntityType}('NAUO6','Conveyer Assembly <1>','',#3,#18,$${usageQuantityArg});`,
              `#107=${assemblyUsageEntityType}('NAUO8','Wheel <1>','',#15,#24,$${usageQuantityArg});`,
              `#108=${assemblyUsageEntityType}('NAUO9','Belt <1>','',#18,#27,$${usageQuantityArg});`,
            ]
          : []),
        ...(options?.duplicateNames
          ? [`#106=${assemblyUsageEntityType}('NAUO7','Spacer duplicate','',#9,#21,$${usageQuantityArg});`]
          : []),
        ...(options?.includeOccurrenceRelationshipMetadata
          ? ["#109=PRODUCT_DEFINITION_OCCURRENCE_RELATIONSHIP('REL1','metadata only',#12,#100);"]
          : []),
      ];

  const quantityEntities = assemblyUsageEntityType === "QUANTIFIED_ASSEMBLY_COMPONENT_USAGE"
    ? [`#200=MEASURE_WITH_UNIT(COUNT_MEASURE(${options?.quantifiedQuantity ?? 1}),$);`]
    : [];

  return ["ISO-10303-21;", "DATA;", ...products, ...quantityEntities, ...edges, "ENDSEC;", "END-ISO-10303-21;"].join("\n");
}

function cadFixture(options?: { movedPart?: boolean; includeIntake?: boolean; renumberSourceIds?: boolean }) {
  const rootSourceId = options?.renumberSourceIds ? "asm-root-reexport" : "asm-root";
  const shooterSourceId = options?.renumberSourceIds ? "asm-shooter-reexport" : "asm-shooter";
  const intakeSourceId = options?.renumberSourceIds ? "asm-intake-reexport" : "asm-intake";

  return JSON.stringify({
    rootName: "Robot master assembly",
    units: "millimeter",
    assemblyNodes: [
      {
        sourceId: rootSourceId,
        parentSourceId: null,
        name: "ASM - Robot",
        instancePath: "/Robot",
        depth: 0,
        inferredType: "ROOT",
        stableSignature: "asm:path:/Robot",
      },
      {
        sourceId: shooterSourceId,
        parentSourceId: rootSourceId,
        name: "MECH - Shooter - Flywheel",
        instancePath: "/Robot/MECH - Shooter - Flywheel",
        depth: 1,
        inferredType: "MECHANISM_CANDIDATE",
        stableSignature: "asm:path:/Robot/MECH - Shooter - Flywheel",
      },
      ...(options?.includeIntake
        ? [
            {
              sourceId: intakeSourceId,
              parentSourceId: rootSourceId,
              name: "MECH - Intake",
              instancePath: "/Robot/MECH - Intake",
              depth: 1,
              inferredType: "MECHANISM_CANDIDATE",
              stableSignature: "asm:path:/Robot/MECH - Intake",
            },
          ]
        : []),
    ],
    partDefinitions: [
      {
        sourceId: "part-spacer",
        name: "PRT - Shooter - Flywheel - Spacer",
        partNumber: "SHR-001",
        material: null,
        stableSignature: "part:number:SHR-001",
      },
    ],
    partInstances: [
      {
        sourceId: "inst-spacer-1",
        partDefinitionSourceId: "part-spacer",
        parentAssemblySourceId: options?.movedPart ? intakeSourceId : shooterSourceId,
        instancePath: options?.movedPart
          ? "/Robot/MECH - Intake/Spacer-1"
          : "/Robot/MECH - Shooter - Flywheel/Spacer-1",
        quantity: 1,
        stableSignature: "inst:path:/Robot/Spacer-1",
      },
    ],
  });
}

async function uploadStep(app: Awaited<ReturnType<typeof import("../src/app").buildApp>>, label: string, fileText: string) {
  const response = await app.inject({
    method: "POST",
    url: "/api/cad/step-imports",
    payload: {
      fileName: `${label}.step`,
      fileText,
      label,
      projectId: "project-robot-2026",
      seasonId: "default-season",
    },
  });
  assert.equal(response.statusCode, 201, response.body);
  return response.json() as {
    importRun: { id: string; status: string; originalFilename: string; rawSummaryJson: Record<string, unknown> };
    snapshot: { id: string; status: string; previousSnapshotId: string | null };
    summary: {
      assemblyCount: number;
      partDefinitionCount: number;
      partInstanceCount: number;
      warningCount: number;
      configuredParserMode?: string;
      actualParserVersion?: string;
      parserUsedPlaceholder?: boolean;
      entityCount?: number;
      productCount?: number;
      productDefinitionFormationCount?: number;
      productDefinitionCount?: number;
      nextAssemblyUsageOccurrenceCount?: number;
      rootNames?: string[];
      topLevelAssemblyNames?: string[];
      firstTenAssemblyNames?: string[];
      rawStats?: {
        entityCount?: number;
        productCount?: number;
        productDefinitionFormationCount?: number;
        productDefinitionCount?: number;
        nextAssemblyUsageOccurrenceCount?: number;
        assemblyUsageCount?: number;
        rootCount?: number;
        rootNames?: string[];
        topLevelAssemblyNames?: string[];
      };
    };
  };
}

function multipartStepPayload(input: {
  boundary: string;
  fileName: string;
  label: string;
  fileBuffer: Buffer;
  fileFirst?: boolean;
  fileContentType?: string;
  optimizedPreview?: Buffer;
  projectId?: string;
  seasonId?: string;
  requestedBy?: string;
}) {
  const chunks: Buffer[] = [];
  const append = (value: string) => chunks.push(Buffer.from(value, "utf8"));

  const appendFields = () => {
    append(`--${input.boundary}\r\n`);
    append(`Content-Disposition: form-data; name="label"\r\n\r\n`);
    append(`${input.label}\r\n`);
    append(`--${input.boundary}\r\n`);
    append(`Content-Disposition: form-data; name="projectId"\r\n\r\n`);
    append(`${input.projectId ?? "project-robot-2026"}\r\n`);
    append(`--${input.boundary}\r\n`);
    append(`Content-Disposition: form-data; name="seasonId"\r\n\r\n`);
    append(`${input.seasonId ?? "default-season"}\r\n`);
    if (input.requestedBy !== undefined) {
      append(`--${input.boundary}\r\n`);
      append(`Content-Disposition: form-data; name="requestedBy"\r\n\r\n`);
      append(`${input.requestedBy}\r\n`);
    }
  };
  const appendFile = () => {
    append(`--${input.boundary}\r\n`);
    append(`Content-Disposition: form-data; name="file"; filename="${input.fileName}"\r\n`);
    append(`Content-Type: ${input.fileContentType ?? "model/step"}\r\n\r\n`);
    chunks.push(input.fileBuffer);
    append("\r\n");
  };

  if (input.fileFirst) {
    appendFile();
    appendFields();
  } else {
    appendFields();
    appendFile();
  }
  if (input.optimizedPreview) {
    append(`--${input.boundary}\r\n`);
    append('Content-Disposition: form-data; name="optimizedModel"; filename="assembly.glb"\r\n');
    append("Content-Type: model/gltf-binary\r\n\r\n");
    chunks.push(input.optimizedPreview);
    append("\r\n");
  }
  append(`--${input.boundary}--\r\n`);

  return Buffer.concat(chunks);
}

test("failed STEP finalization leaves snapshot, import run, and audit unchanged", async () => {
  await withIntegrationApp(async ({ app, resetLimits }) => {
    resetCadRuntimeStore();

    const result = await uploadStep(app, "rollback-finalize", cadFixture());
    const actionCountBeforeFinalize = getSnapshot().actions?.length ?? 0;
    resetLimits();

    setCadRuntimeStoreFinalizeFailureForTest(new Error("simulated finalize persistence failure"));

    try {
      const failed = await app.inject({
        method: "POST",
        url: `/api/cad/snapshots/${result.snapshot.id}/finalize`,
        payload: { allowUnresolved: true, finalizedBy: "mentor@example.com" },
      });
      assert.equal(failed.statusCode, 500, failed.body);
      assert.equal(getSnapshot().actions?.length ?? 0, actionCountBeforeFinalize);
    } finally {
      setCadRuntimeStoreFinalizeFailureForTest(null);
    }
    resetLimits();

    const snapshotResponse = await app.inject({
      method: "GET",
      url: `/api/cad/snapshots/${result.snapshot.id}`,
    });
    assert.equal(snapshotResponse.statusCode, 200, snapshotResponse.body);
    const snapshotBody = snapshotResponse.json() as { item: { status: string; finalizedAt: string | null; finalizedBy: string | null } };
    assert.equal(snapshotBody.item.status, result.snapshot.status);
    assert.equal(snapshotBody.item.finalizedAt, null);
    assert.equal(snapshotBody.item.finalizedBy, null);
    resetLimits();

    const importRunResponse = await app.inject({
      method: "GET",
      url: `/api/cad/import-runs/${result.importRun.id}`,
    });
    assert.equal(importRunResponse.statusCode, 200, importRunResponse.body);
    assert.equal((importRunResponse.json() as { item: { status: string } }).item.status, result.importRun.status);
  });
});

test("STEP upload serves its optimized GLB and original source bytes", async () => {
  await withIntegrationApp(async ({ app, resetLimits }) => {
    const original = Buffer.from(stepEntityFixture());
    const glbJson = '{"asset":{"version":"2.0"}}  ';
    const preview = Buffer.alloc(20 + Buffer.byteLength(glbJson));
    preview.write("glTF");
    preview.writeUInt32LE(2, 4);
    preview.writeUInt32LE(preview.length, 8);
    preview.writeUInt32LE(Buffer.byteLength(glbJson), 12);
    preview.write("JSON", 16);
    preview.write(glbJson, 20);
    const boundary = "cad-preview-fixture-boundary";
    const response = await app.inject({
      method: "POST",
      url: "/api/cad/step-imports",
      headers: { "content-type": `multipart/form-data; boundary=${boundary}` },
      payload: multipartStepPayload({
        boundary, fileName: "assembly.step", label: "Preview fixture", fileBuffer: original,
        optimizedPreview: preview,
      }),
    });
    assert.equal(response.statusCode, 201, response.body);
    const assetId = response.json().snapshot.uploadedFileId;
    assert.ok(assetId);

    resetLimits();
    const optimized = await app.inject({
      method: "GET",
      url: "/api/cad/optimized-preview?projectId=project-robot-2026&seasonId=default-season",
    });
    assert.equal(optimized.statusCode, 200, optimized.body);
    assert.equal(optimized.headers["content-type"], "model/gltf-binary");
    assert.deepEqual(optimized.rawPayload, preview);

    resetLimits();
    const source = await app.inject({ method: "GET", url: `/api/cad/assets/${assetId}/source` });
    assert.equal(source.statusCode, 200, source.body);
    assert.deepEqual(source.rawPayload, original);
  }, { env: { CAD_STEP_PARSER_MODE: "step_text" } });
});
