pub async fn run(
    wrpc: &crate::Client,
) -> ::anyhow::Result<()> {
    let mut clt = wrpc.connect().await?;
    let faux_result = false;
    let faux_option = true;
    match crate::client::the::test::i::no_clobber(&mut clt, faux_result, faux_option).await? {
        Ok(_) => {}
        Err(None) => {}
        Err(Some(_)) => {}
    };
    Ok(())
}
