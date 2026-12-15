enum Size { N = 4 };
        struct S { uint8_t data[N]; uint8_t more[(N + 1) * 2]; };
        void after(void);