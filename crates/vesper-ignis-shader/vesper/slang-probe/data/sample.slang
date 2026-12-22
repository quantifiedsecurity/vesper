struct Particle {
    float4 position;
    float4 velocity;
};
[[vk::binding(0, 0)]] RWStructuredBuffer<Particle> particles;

[shader("compute")]
[numthreads(1, 1, 1)]
void integrate(uint3 thread : SV_DispatchThreadID)
{
    particles[thread.x].position += particles[thread.x].velocity;
}

[shader("compute")]
[numthreads(1, 1, 1)]
void reverse(uint3 thread : SV_DispatchThreadID)
{
    particles[thread.x].velocity = -particles[thread.x].velocity;
}
