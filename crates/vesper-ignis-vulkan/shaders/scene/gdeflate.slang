// Raw GDeflate pages, one independent decoder per workgroup. Refills are
// ordered by lane, even when the preceding symbol is a back-reference.
// All offsets are relative to the current page. Status stays zero on error.
[[vk::binding(0,0)]] StructuredBuffer<uint> compressed;
[[vk::binding(1,0)]] StructuredBuffer<uint4> pages;
[[vk::binding(2,0)]] RWStructuredBuffer<uint> decoded;

#if WRITE_TEXTURE
[[vk::binding(3,0)]] [[vk::image_format("rgba8")]] RWTexture2D<float4> image;
#endif

static const uint LANES = 32;
static const uint WORD = 32;
static const uint BYTE_BITS = 8;
static const uint WORD_BYTES = 4;
static const uint MAX_BITS = 15;
static const uint LITERALS = 288;
static const uint DISTANCES = 32;
static const uint CODE_COUNT = 19;
static const uint END_BLOCK = 256;
static const uint STORED = 0;
static const uint FIXED = 1;
static const uint DYNAMIC = 2;
static const uint INVALID = 0xffffffff;
static const uint LONG_RUN = 285;
static const uint REPEAT_LAST = 16;
static const uint REPEAT_ZERO = 17;
static const uint REPEAT_LONG = 18;
static const uint MIN_MATCH = 3;
static const uint ORDER[CODE_COUNT] = {16,17,18,0,8,7,9,6,10,5,11,4,12,3,13,2,14,1,15};
static const uint LENGTHS[] = {3,4,5,6,7,8,9,10,11,13,15,17,19,23,27,31,35,43,51,59,67,83,99,115,131,163,195,227,3};
static const uint EXTRA[] = {0,0,0,0,0,0,0,0,1,1,1,1,2,2,2,2,3,3,3,3,4,4,4,4,5,5,5,5,16};
static const uint DIST[] = {1,2,3,4,5,7,9,13,17,25,33,49,65,97,129,193,257,385,513,769,1025,1537,2049,3073,4097,6145,8193,12289,16385,24577,32769,49153};

groupshared uint low[LANES], high[LANES], available[LANES], pending[LANES];
groupshared uint cursor, limit;
groupshared bool valid;
groupshared uint lengths[LITERALS+DISTANCES];
groupshared uint symbols[LITERALS+DISTANCES];
groupshared uint counts[2][MAX_BITS+1];

uint mask(uint n) { return (1u << n) - 1; }

// Each symbol and its extra bits are consumed as one unit. The next word
// belongs to the first lane falling below a word of lookahead.
uint consume(uint lane, uint n) {
    uint bits = low[lane] & mask(n);
    if (n == 0) return 0;
    if (available[lane] < n) { valid=false; return 0; }
    low[lane] = (low[lane] >> n) | (high[lane] << (WORD-n));
    high[lane] >>= n;
    available[lane] -= n;
    if (available[lane] < WORD && cursor < limit) {
        uint next = compressed[cursor++];
        uint shift = available[lane];
        low[lane] |= next << shift;
        high[lane] = shift == 0 ? 0 : next >> (WORD-shift);
        available[lane] += WORD;
    }
    return bits;
}

// Canonical Huffman codes, ordered first by code length then by symbol.
bool build(uint tree, uint first, uint count) {
    uint offsets[MAX_BITS+1];
    for (uint i=0; i<=MAX_BITS; ++i) counts[tree][i]=0;
    for (uint i=0; i<count; ++i) counts[tree][lengths[first+i]]++;
    uint left=1, next=first;
    for (uint i=1; i<=MAX_BITS; ++i) {
        left *= 2;
        if (counts[tree][i]>left) return false;
        left -= counts[tree][i];
        offsets[i]=next;
        next+=counts[tree][i];
    }
    for (uint i=0; i<count; ++i) {
        uint n=lengths[first+i];
        if (n!=0) symbols[offsets[n]++]=i;
    }
    return true;
}

uint symbol(uint tree, uint first, uint bits, out uint n) {
    uint code=0, base=0;
    for (n=1; n<=MAX_BITS; ++n) {
        code = code*2 + (bits & 1);
        bits >>= 1;
        uint count=counts[tree][n];
        if (code>=base && code-base<count) return symbols[first + code-base];
        base=(base+count)*2;
        first+=count;
    }
    return INVALID;
}

bool dynamicLengths(out uint literals, out uint distances) {
    const uint COUNT_BITS=5, ORDER_BITS=4, MIN_ORDER=4, CODE_BITS=3;
    literals=END_BLOCK+1+consume(0,COUNT_BITS);
    distances=1+consume(0,COUNT_BITS);
    uint entries=MIN_ORDER+consume(0,ORDER_BITS);
    for (uint i=0; i<CODE_COUNT; i++) lengths[i]=0;
    for (uint i=0; i<entries; i++) lengths[ORDER[i]]=consume(i,CODE_BITS);
    if (!build(0,0,CODE_COUNT)) return false;
    uint total=literals+distances;
    uint pos=0, lane=0;
    while (valid && pos<total) {
        uint n;
        uint s=symbol(0,0,low[lane],n);
        if (s==INVALID || (s==REPEAT_LAST && pos==0)) return false;
        uint length=s;
        uint extra=0, run=1;
        if (s>=REPEAT_LAST) {
            length=0;
            if (s==REPEAT_LAST) length=lengths[pos-1];
            const uint SHORT_REPEAT_BASE=3, LONG_REPEAT_BASE=11;
            const uint LAST_BITS=2, ZERO_BITS=3, LONG_ZERO_BITS=7;
            extra=s==REPEAT_LAST ? LAST_BITS : s==REPEAT_ZERO ? ZERO_BITS : LONG_ZERO_BITS;
            run=(s==REPEAT_LONG ? LONG_REPEAT_BASE : SHORT_REPEAT_BASE)+((low[lane]>>n)&mask(extra));
        }
        if (run>total-pos) return false;
        consume(lane,n+extra);
        for (uint j=0;j<run;j++) lengths[pos++]=length;
        lane=(lane+1)%LANES;
    }
    return valid;
}

void put(uint output, uint pos, uint value) {
    decoded[output+pos/WORD_BYTES] |= value << ((pos%WORD_BYTES)*BYTE_BITS);
}

bool block(uint literals, uint output, uint size, inout uint pos) {
    uint lane=0;
    while (valid) {
        if (pending[lane]!=0) {
            consume(lane,pending[lane]);
            pending[lane]=0;
        } else {
            uint n;
            uint s=symbol(0,0,low[lane],n);
            if (s>LONG_RUN) return false;
            if (s==END_BLOCK) {
                consume(lane,n);
                // Finish the current round's distances before moving to
                // those belonging to copies earlier in this round.
                for (uint j=1;j<LANES;j++) {
                    uint i=(lane+j)%LANES;
                    consume(i,pending[i]);
                    pending[i]=0;
                }
                return valid;
            }
            if (pos>=size) return false;
            if (s<END_BLOCK) {
                consume(lane,n);
                put(output,pos++,s);
            } else {
                uint index=s-END_BLOCK-1;
                uint extra=EXTRA[index];
                uint run=LENGTHS[index]+((low[lane]>>n)&mask(extra));
                consume(lane,n+extra);
                if (!valid || run>size-pos) return false;
                // Peek now to support overlapping copies. Consume the
                // distance only when this lane's next turn arrives.
                uint d=symbol(1,literals,low[lane],n);
                if (d>=DISTANCES) return false;
                extra=d<4 ? 0 : d/2-1;
                uint distance=DIST[d]+((low[lane]>>n)&mask(extra));
                if (distance>pos) return false;
                pending[lane]=n+extra;
                for (uint j=0;j<run;j++) {
                    uint from=pos-distance;
                    uint b=decoded[output+from/WORD_BYTES]>>((from%WORD_BYTES)*BYTE_BITS);
                    put(output,pos++,b&mask(BYTE_BITS));
                }
            }
        }
        lane=(lane+1)%LANES;
    }
    return false;
}

[shader("compute")]
[numthreads(1,1,1)]
void decompress(uint3 id:SV_GroupID) {
    uint4 page=pages[id.x];
    cursor=page.x;
    limit=page.y;
    uint status=page.z,output=status+1,size=page.w;
    valid=true;
    decoded[status]=0;
    for (uint i=0;i<(size+WORD_BYTES-1)/WORD_BYTES;i++) decoded[output+i]=0;
    for (uint i=0;i<LANES;i++) {
        low[i]=compressed[cursor++];
        high[i]=pending[i]=0;
        available[i]=WORD;
    }
    bool last=false;
    uint pos=0;
    const uint HEADER_BITS=3, STORED_BITS=16;
    while (valid && !last) {
        uint header=consume(0,HEADER_BITS);
        last=(header&1)!=0;
        uint kind=header>>1;
        if (kind==STORED) {
            uint count=consume(0,STORED_BITS);
            if (count>size-pos) return;
            for (uint i=0;i<count;i++) put(output,pos++,consume(i%LANES,BYTE_BITS));
        } else {
            uint literals=LITERALS,distances=DISTANCES;
            if (kind==FIXED) {
                // RFC 1951 section 3.2.6, extended distance alphabet.
                const uint MID=144, END=280, LOW_BITS=8, HIGH_BITS=9, END_BITS=7, DIST_BITS=5;
                for (uint i=0;i<LITERALS;i++) lengths[i]=i<MID?LOW_BITS:i<END_BLOCK?HIGH_BITS:i<END?END_BITS:LOW_BITS;
                for (uint i=0;i<DISTANCES;i++) lengths[LITERALS+i]=DIST_BITS;
            } else if (kind==DYNAMIC) {
                if (!dynamicLengths(literals,distances)) return;
            } else return;
            if (lengths[END_BLOCK]==0 || !build(0,0,literals) || !build(1,literals,distances)) return;
            if (!block(literals,output,size,pos)) return;
        }
    }
    if (!valid || pos != size) return;
#if WRITE_TEXTURE
    // Each previous page contributed one status word ahead of its payload.
    uint firstPixel = status - id.x;
    uint width, height;
    image.GetDimensions(width, height);
    const uint4 CHANNEL_SHIFTS = uint4(0, 8, 16, 24);
    const uint UNORM_MAX = 255;
    for (uint i=0; i<size/WORD_BYTES; ++i) {
        uint pixel=firstPixel+i;
        uint4 channels=(decoded[output+i] >> CHANNEL_SHIFTS) & UNORM_MAX;
        image[uint2(pixel%width,pixel/width)]=float4(channels)/float(UNORM_MAX);
    }
#endif
    decoded[status]=size;
}
