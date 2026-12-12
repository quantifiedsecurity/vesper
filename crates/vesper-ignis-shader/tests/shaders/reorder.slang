// Ray generation can regroup shading by material before fetching its color.
[[vk::binding(0, 0)]] StructuredBuffer<uint> materials;
[[vk::binding(1, 0)]] StructuredBuffer<float4> palette;
[[vk::binding(2, 0)]] RWStructuredBuffer<float4> pixels;
static const uint MATERIAL_BITS = 8;
static const uint MATERIAL_MASK = (1u << MATERIAL_BITS) - 1;

[shader("raygeneration")]
void shadeByMaterial() {
    uint id = DispatchRaysIndex().x;
    uint material = materials[id] & MATERIAL_MASK;
    ReorderThread(material, MATERIAL_BITS);
    pixels[id] = palette[material];
}
