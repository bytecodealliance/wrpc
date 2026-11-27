use crate::server::exports::the::test::i::Handler;

#[derive(Clone)]
pub struct Component(pub crate::Client);

impl Handler for Component {
    async fn no_clobber(
        &self,
        _faux_result: crate::server::exports::the::test::i::Result,
        _faux_option: crate::server::exports::the::test::i::Option,
    ) -> ::std::io::Result<Result<(), Option<bool>>> {
        Ok(Err(None))
    }
}
