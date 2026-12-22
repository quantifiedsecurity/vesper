// Input slots match the Vulkan descriptor table. The host supplies constants
// for the transposed tile stride, columns and expansion workgroup size.
#if HEAP
struct Slots {
    uint tileIndex;
    uint geometryIndex;
    uint primitiveIndex;
    uint vertexIndex;
    uint sceneIndex;
};
[[vk::push_constant]] ConstantBuffer<Slots> slots;
#define tiles (*DescriptorHandle<StructuredBuffer<uint>>(uint2(slots.tileIndex,0)))
#define geometry (*DescriptorHandle<StructuredBuffer<float4>>(uint2(slots.geometryIndex,0)))
#define primitives (*DescriptorHandle<StructuredBuffer<uint2>>(uint2(slots.primitiveIndex,0)))
#define expanded (*DescriptorHandle<RWStructuredBuffer<float4>>(uint2(slots.vertexIndex,0)))
#define world (*DescriptorHandle<RaytracingAccelerationStructure>(uint2(slots.sceneIndex,0)))
#else
[[vk::binding(0, 0)]] StructuredBuffer<uint> tiles;
[[vk::binding(1, 0)]] StructuredBuffer<float4> geometry;
[[vk::binding(2, 0)]] StructuredBuffer<uint2> primitives;
[[vk::binding(3, 0)]] RWStructuredBuffer<float4> expanded;
[[vk::binding(4, 0)]] RaytracingAccelerationStructure world;
#endif

static const uint INACTIVE = 0xffffffffu;
static const uint CORNERS = 3;
static const uint ALBEDO = CORNERS;
static const uint TRIANGLE_WORDS = CORNERS + 1;
static const float AMBIENT = 0.15;
static const float RAY_BIAS = 0.0001;
static const float3 LIGHT = float3(-0.5, 0.75, -1.0);

uint lane(uint instance, uint column) {
    return (instance / LANES * COLUMNS + column) * LANES + instance % LANES;
}

[shader("compute")]
[numthreads(BLOCK, 1, 1)]
void expandInstances(uint3 id : SV_DispatchThreadID) {
    uint count, stride;
    primitives.GetDimensions(count, stride);
    if (id.x >= count) return;
    uint2 pair = primitives[id.x];
    bool active = pair.x != INACTIVE;
    float3 offset = 0.0;
    if (active) {
        offset = asfloat(uint3(tiles[lane(pair.x, WORLD_X)], tiles[lane(pair.x, WORLD_Y)],
                               tiles[lane(pair.x, WORLD_Z)]));
    }
    for (uint i = 0; i < CORNERS; i++) {
        float3 p = 0.0;
        if (active) p = geometry[pair.y * TRIANGLE_WORDS + i].xyz + offset;
        expanded[id.x * CORNERS + i] = float4(p, 1.0);
    }
}

struct Vertex {
    float4 position : SV_Position;
    float3 point : TEXCOORD0;
    nointerpolation float3 normal : TEXCOORD1;
    nointerpolation float3 albedo : TEXCOORD2;
};

[shader("mesh")]
[numthreads(1, 1, 1)]
[outputtopology("triangle")]
void meshMain(uint3 group : SV_GroupID, out vertices Vertex outputVertices[3],
              out indices uint3 indices[1]) {
    uint2 pair = primitives[group.x];
    bool active = false;
    if (pair.x != INACTIVE) active = tiles[lane(pair.x, VISIBLE)] != 0;
    SetMeshOutputCounts(active ? CORNERS : 0, active ? 1 : 0);
    if (!active) return;
    uint base = group.x * CORNERS;
    float3 a = expanded[base].xyz;
    float3 normal = normalize(cross(expanded[base + 1].xyz - a, expanded[base + 2].xyz - a));
    for (uint i = 0; i < CORNERS; i++) {
        float3 p = expanded[base + i].xyz;
        Vertex v;
        v.position = float4(p.x, -p.y, p.z, 1.0);
        v.point = p;
        v.normal = normal;
        v.albedo = geometry[pair.y * TRIANGLE_WORDS + ALBEDO].rgb;
        outputVertices[i] = v;
    }
    indices[0] = uint3(0, 1, 2);
}

[shader("fragment")]
float4 illuminate(Vertex input) : SV_Target {
    RayDesc ray;
    ray.Origin = input.point;
    ray.Direction = normalize(LIGHT);
    ray.TMin = RAY_BIAS;
    ray.TMax = 1e20;
    RayQuery<RAY_FLAG_FORCE_OPAQUE | RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH> query;
    query.TraceRayInline(world, RAY_FLAG_NONE, 0xff, ray);
    while (query.Proceed()) {}
    float energy = query.CommittedStatus() == COMMITTED_NOTHING ?
        abs(dot(input.normal, ray.Direction)) : 0.0;
#if LOCAL_LIGHTING
    return float4(input.albedo, energy);
#else
    return float4(input.albedo * (AMBIENT + (1.0 - AMBIENT) * energy), 1.0);
#endif
}

#if LOCAL_LIGHTING
[[vk::binding(5, 0)]] [[vk::input_attachment_index(0)]]
SubpassInput<float4> material;

[shader("vertex")]
float4 cover(uint id : SV_VertexID) : SV_Position {
    // Oversized triangle covers the viewport without diagonal seams.
    return float4(id == 1 ? 3.0 : -1.0, id == 2 ? 3.0 : -1.0, 0.0, 1.0);
}

[shader("fragment")]
void resolveLight([[vk::location(1)]] out float4 result : SV_Target1) {
    float4 sample = material.SubpassLoad();
    result = float4(sample.rgb * (AMBIENT + (1.0 - AMBIENT) * sample.a), 1.0);
}
#endif
