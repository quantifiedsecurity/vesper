// One subgroup decodes a matrix of latent material samples. Inputs and
// weights are half precision. Bias and accumulation use full precision.
using namespace linalg;
typealias Samples = CoopMat<half, MemoryScope.Subgroup, ROWS, CHANNELS, CoopMatMatrixUse.MatrixA>;
typealias Weights = CoopMat<half, MemoryScope.Subgroup, CHANNELS, OUTPUTS, CoopMatMatrixUse.MatrixB>;
typealias Tile = CoopMat<float, MemoryScope.Subgroup, ROWS, OUTPUTS, CoopMatMatrixUse.MatrixAccumulator>;
[[vk::binding(0,0)]] StructuredBuffer<half> samples;
[[vk::binding(1,0)]] StructuredBuffer<half> weights;
[[vk::binding(2,0)]] StructuredBuffer<float> bias;
[[vk::binding(3,0)]] RWStructuredBuffer<float> decoded;

[shader("compute")]
[numthreads(SUBGROUP,1,1)]
void decodeMaterial() {
    Samples a = Samples.Load<CoopMatMatrixLayout.RowMajor>(samples,0,CHANNELS);
    Weights b = Weights.Load<CoopMatMatrixLayout.RowMajor>(weights,0,OUTPUTS);
    Tile c = Tile.Load<CoopMatMatrixLayout.RowMajor>(bias,0,OUTPUTS);
    Tile result = coopMatMulAdd<float,false>(a,b,c);
    for (uint i = 0; i < result.GetLength(); i++) result[i] = saturate(result[i]);
    result.Store<CoopMatMatrixLayout.RowMajor>(decoded,0,OUTPUTS);
}
