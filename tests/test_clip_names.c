#include "../pc/compat.h"
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
int main(int argc, char **argv) {
    assert(argc == 2);
    FILE *f=fopen(argv[1],"rb");
    assert(f && !fseek(f,0,SEEK_END));
    size_t sz=ftell(f);
    rewind(f);
    uint8_t *lan=malloc(sz);
    assert(lan && fread(lan,1,sz,f)==sz);
    fclose(f);
    unsigned count=lan_word(lan+16),index=lan_word(lan+20),names=lan_word(lan+24);
    for (unsigned base=0;base<count;base+=64) {
        uint8_t buf[2304]={0};
        unsigned n=count-base<64 ? count-base:64;
        for (unsigned i=0;i<n;i++) memcpy(buf+i*4,lan+index+8*(base+i),4);
        assert(!clip_names(buf,lan,sz));
        for (unsigned i=0;i<n;i++) {
            size_t off=lan_word(lan+index+8*(base+i)+4);
            assert(!strncmp((char*)buf+256+i*32,(char*)lan+names+off,31));
        }
    }
    printf("%u clip names checked\n",count);
    free(lan);
}
