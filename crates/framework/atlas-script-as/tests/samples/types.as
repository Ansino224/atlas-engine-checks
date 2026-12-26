// Type forms.
const int limit = 10;
const array<const string>@ names;
array<array<int>> nested;
array<array<array<int>>@> deep;
dictionary@[] table;
Obj@ const fixed = null;
const Obj@ const both = null;
::Outer::Inner value;
Outer<int>::Item item;
auto inferred = 1;
int8 a8;
int16 a16;
int32 a32;
int64 a64;
uint u;
uint8 u8;
uint16 u16;
uint32 u32;
uint64 big = 0;
float f;
double d;
bool flag;

void take(const ? &in anything, int &inout both, Obj@ &out made) {}

int &refReturn(int &in x) {
    return x;
}

const string &constRef() {
    return names[0];
}
