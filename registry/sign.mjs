import { readFile, writeFile } from "node:fs/promises";
import { createPrivateKey, createPublicKey, sign } from "node:crypto";
import { pathToFileURL } from "node:url";

const domain = "nemory-model-server/package-registry/v1";
const roles = new Set(["projector", "ple", "draft", "auxiliary", "mtp", "loop", "strataVision"]);
const slug = /^[A-Za-z0-9][A-Za-z0-9_.-]*\/[A-Za-z0-9][A-Za-z0-9_.-]*$/;
const revisionPattern = /^[a-f0-9]{40}$/;
const pathOk = path => typeof path === "string" && path.split("/").every(part =>
  part && part !== "." && part !== ".." && !/[. ]$/u.test(part) &&
  !/[\x00-\x1f\x7f\\:*?"<>|,;#]/u.test(part) &&
  !/^(?:con|prn|aux|nul|com[1-9¹²³]|lpt[1-9¹²³])(?:\.|$)/iu.test(part));
const unique = items => new Set(items).size === items.length;
const valid = (predicate, description) => {
  if (!predicate) throw Error(description);
};

export function encodeRegister(record, pem, expectedPublicKey) {
  const key = createPrivateKey(pem);
  valid(key.asymmetricKeyType === "ed25519", "An Ed25519 signing key is required.");
  const publicKey = createPublicKey(key).export({format:"der",type:"spki"}).subarray(-32).toString("base64");
  valid(publicKey === expectedPublicKey?.trim(), "The signing key does not match NMS_REGISTRY_PUBLIC_KEY.");
  const payload = Buffer.from(JSON.stringify(record));
  const result = JSON.stringify({payload:payload.toString("base64"),signature:sign(null,payload,key).toString("base64")})+"\n";
  valid(Buffer.byteLength(result)<=8*1024*1024, "Registry envelope is too large.");
  return result;
}

export async function validateRegister(record) {
  valid(record.domain === domain && Number.isSafeInteger(record.sequence) && record.sequence > 0, "Invalid registry domain or sequence.");
  valid(Array.isArray(record.variants) && record.variants.length <= 4000, "Invalid registry size.");
  const roots = new Set();
  const repositories = new Map();
  function verifyAsset(asset, variant) {
    valid(pathOk(asset.path) && Number.isSafeInteger(asset.size) && asset.size>0 && /^[a-f0-9]{64}$/.test(asset.sha256),
      `Invalid file record: ${asset.path}`);
    const repo = asset.repo ?? variant.repo;
    const revision = asset.revision ?? variant.revision;
    valid((asset.repo == null) === (asset.revision == null) && slug.test(repo) && pathOk(repo) && revisionPattern.test(revision),
      `Invalid pinned source: ${asset.path}`);
    const key = `${repo}/tree/${revision}`;
    const files = repositories.get(key) ?? new Map();
    const name = asset.path.toLowerCase(), previous = files.get(name);
    valid(!previous || (previous.path === asset.path && previous.size === asset.size && previous.sha256 === asset.sha256),
      `Inconsistent identity: ${repo}/${asset.path}`);
    files.set(name,asset);
    repositories.set(key,files);
  }
  for (const variant of record.variants) {
    valid(slug.test(variant.repo) && pathOk(variant.repo) && revisionPattern.test(variant.revision) &&
      typeof variant.label === "string" && variant.label.trim() && Buffer.byteLength(variant.label)<=120 && !/[\x00-\x1f\x7f]/u.test(variant.label),
      `Invalid variant: ${variant.label}`);
    const main = variant.main;
    const identity = `${variant.repo}/${main.path}`.toLowerCase();
    valid(!roots.has(identity) && !main.repo && !main.revision && /\.(?:gguf|strata)$/i.test(main.path), `Invalid or duplicated main file: ${identity}`);
    roots.add(identity);
    verifyAsset(main,variant);
    valid(Array.isArray(variant.layouts) && variant.layouts.length>0 && unique(variant.layouts.map(layout=>layout.runtime)),
      `Invalid runtime layouts: ${identity}`);
    for (const layout of variant.layouts) {
      const parts = layout.parts ?? [], groups = layout.options ?? [];
      valid(["llama","strata"].includes(layout.runtime) && (layout.runtime==="llama" ? /\.gguf$/i.test(main.path) : !parts.length),
        `Invalid runtime binding: ${identity}`);
      valid(parts.length<=255 && parts.every(asset=>/\.gguf$/i.test(asset.path)) && unique(groups.map(group=>group.role)),
        `Invalid shards or roles: ${identity}`);
      for (const group of groups) {
        valid(roles.has(group.role) && typeof group.required==="boolean" && group.files.length>0 && group.files.length<=32 &&
          (layout.runtime==="strata" || ["projector","ple","draft"].includes(group.role)),`Invalid accessory group: ${identity}`);
      }
      const files = parts.concat(groups.flatMap(group=>group.files));
      valid(unique([main,...files].map(asset=>asset.path.toLowerCase())),`Duplicate path in layout: ${identity}`);
      for (const asset of files) verifyAsset(asset,variant);
    }
  }
  for (const [source, files] of repositories) {
    const url = new URL(`https://huggingface.co/api/models/${source}?recursive=true&expand=false`);
    let next = url;
    while (next && files.size) {
      const response = await fetch(next,{redirect:"error",signal:AbortSignal.timeout(30_000)});
      valid(response.ok,`Hub tree unavailable (${response.status}): ${source}`);
      for (const entry of await response.json()) {
        const path = entry.path?.toLowerCase();
        const asset = files.get(path);
        if (!asset || entry.type!=="file") continue;
        valid(entry.path===asset.path && entry.size===asset.size && entry.lfs?.oid===asset.sha256,`Hub identity differs: ${source}/${asset.path}`);
        files.delete(path);
      }
      const link = response.headers.get("link")?.match(/<([^>]+)>;\s*rel="next"/);
      next = link ? new URL(link[1],url) : null;
      valid(!next || (next.origin===url.origin && next.pathname===url.pathname), "Unexpected Hub pagination URL.");
    }
    valid(!files.size,`Files missing from pinned Hub tree: ${source} (${[...files.values()].map(file=>file.path).join(", ")})`);
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [, , input, output] = process.argv;
  valid(input,"Usage: node registry/sign.mjs registry/packages.json [envelope.json]");
  const record=JSON.parse(await readFile(input,"utf8"));
  await validateRegister(record);
  if (output) {
    const key=process.env.NMS_REGISTRY_SIGNING_KEY;
    valid(key,"NMS_REGISTRY_SIGNING_KEY must contain a PKCS#8 PEM key.");
    await writeFile(output,encodeRegister(record,key,process.env.NMS_REGISTRY_PUBLIC_KEY),{flag:"wx"});
  }
  console.log(`Validated registry revision ${record.sequence} with ${record.variants.length} variants.`);
}
