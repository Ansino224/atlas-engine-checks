// Operators, calls and other expressions.
void expressions() {
    int a = 1 + 2 * 3 - 4 / 2 % 3;
    double p = 2 ** 3 ** 2;
    bool b = a < 3 || a >= 10 && !(a == 5) ^^ a != 2;
    bool w = a > 1 and a <= 9 or not true xor false;
    int bits = (a & 0xf) | (a ^ 3) << 2 >> 1 >>> 1;
    a += 1;
    a -= 1;
    a *= 2;
    a /= 2;
    a %= 3;
    p **= 2;
    a &= 7;
    a |= 8;
    a ^= 1;
    a <<= 1;
    a >>= 1;
    a >>>= 1;
    a = -a + +a - ~a - -a;
    ++a;
    --a;
    a++;
    a--;
    int c = a > 0 ? a : -a;
    Obj@ h = @obj;
    @h = null;
    if (h is null || h !is obj) return;
    h.method(1, name: "x").field[2] = 3;
    table[1, 2] = 4;
    table[key: 1] = 5;
    int n = cast<int>(p);
    float f = float(a);
    array<int> list = {1, 2, {3, 4}, {}};
    auto fn = function(x, y) {
        return x + y;
    };
    callback(function(int v) {
        print(v);
    });
    ns::call(::global, Outer::Inner::value);
    a = (a + 1) * (a - 1);
    string s = "a" "b";
    a = b = c;
    obj.list.insertLast(array<int>(3));
    a = f()(2)[0];
    discard(void, a);
    this.value = super.value;
}
